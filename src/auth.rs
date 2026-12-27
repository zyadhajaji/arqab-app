//! Signing in. Passkeys (WebAuthn: Face ID, fingerprint, Windows Hello) are the
//! normal way; the token from `config.toml` is the recovery key.
//!
//! - A passkey can only be created by someone who has the token, and only on this
//!   computer unless Arqab was started with `--open-to-network`.
//! - A passkey login gives the browser a session cookie (HttpOnly, Secure,
//!   SameSite=Strict) that ends after `SESSION_DAYS`.
//! - The token itself only signs in from this computer (`localhost`), never
//!   through a tunnel or proxy.
//! - Passkeys live in `passkeys.json` and sessions in `sessions.json`, both in
//!   the data folder next to `config.toml`; neither is in the index database.
//!   The running app notices when the CLI changes them.
//!
//! Only what Arqab needs from WebAuthn is implemented: "none" attestation,
//! ES256 and RS256 keys, user verification always required.

use axum::{
    body::Body,
    extract::{ConnectInfo, Request, State},
    http::{header, HeaderMap, StatusCode},
    middleware::Next,
    response::{IntoResponse, Redirect, Response},
    routing::{get, post},
    Json, Router,
};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD as B64, Engine};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

pub const SESSION_COOKIE: &str = "arqab_session";
const SESSION_DAYS: u64 = 30;
const SESSION_SECS: u64 = SESSION_DAYS * 24 * 3600;
const CHALLENGE_SECS: u64 = 300;
const MAX_CHALLENGES: usize = 128;
/// Failed attempts allowed per client within `FAIL_WINDOW_SECS`.
const MAX_FAILS: usize = 5;
const FAIL_WINDOW_SECS: u64 = 300;
const MAX_FAIL_KEYS: usize = 2048;
const MAX_BODY: usize = 64 * 1024;

const FLAG_UP: u8 = 0x01;
const FLAG_UV: u8 = 0x04;
const FLAG_AT: u8 = 0x40;

pub fn now() -> u64 {
    SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// Compares without stopping early, so timing does not leak the token.
pub fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

fn sha256(data: &[u8]) -> [u8; 32] {
    Sha256::digest(data).into()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn random_b64(n: usize) -> String {
    use rand::RngCore;
    let mut buf = vec![0u8; n];
    rand::rng().fill_bytes(&mut buf);
    B64.encode(buf)
}

// ---------- CBOR (the small part WebAuthn uses) ----------

#[derive(Debug, Clone, PartialEq)]
pub enum Cbor {
    Int(i64),
    Bytes(Vec<u8>),
    Text(String),
    Array(Vec<Cbor>),
    Map(Vec<(Cbor, Cbor)>),
    /// true, false, null, undefined
    Simple(u8),
}

impl Cbor {
    /// Reads one value from the start of `input`; returns it and how many bytes it took.
    /// Indefinite lengths, tags and floats are refused: authenticators do not send them here.
    pub fn read(input: &[u8]) -> Option<(Cbor, usize)> {
        let mut pos = 0;
        let v = Self::item(input, &mut pos, 0)?;
        Some((v, pos))
    }

    fn item(b: &[u8], pos: &mut usize, depth: u8) -> Option<Cbor> {
        if depth > 8 {
            return None;
        }
        let first = *b.get(*pos)?;
        *pos += 1;
        let (major, info) = (first >> 5, first & 0x1f);
        let arg: u64 = match info {
            0..=23 => info as u64,
            24..=27 => {
                let n = 1usize << (info - 24);
                let bytes = b.get(*pos..pos.checked_add(n)?)?;
                *pos += n;
                bytes.iter().fold(0u64, |acc, x| (acc << 8) | *x as u64)
            }
            _ => return None,
        };
        let left = b.len() - *pos;
        match major {
            0 => i64::try_from(arg).ok().map(Cbor::Int),
            1 => i64::try_from(arg).ok().map(|n| Cbor::Int(-1 - n)),
            2 | 3 => {
                let n = usize::try_from(arg).ok().filter(|n| *n <= left)?;
                let bytes = b[*pos..*pos + n].to_vec();
                *pos += n;
                if major == 2 {
                    Some(Cbor::Bytes(bytes))
                } else {
                    String::from_utf8(bytes).ok().map(Cbor::Text)
                }
            }
            4 => {
                let n = usize::try_from(arg).ok().filter(|n| *n <= left)?;
                let mut out = Vec::new();
                for _ in 0..n {
                    out.push(Self::item(b, pos, depth + 1)?);
                }
                Some(Cbor::Array(out))
            }
            5 => {
                let n = usize::try_from(arg).ok().filter(|n| *n <= left / 2)?;
                let mut out = Vec::new();
                for _ in 0..n {
                    let k = Self::item(b, pos, depth + 1)?;
                    let v = Self::item(b, pos, depth + 1)?;
                    out.push((k, v));
                }
                Some(Cbor::Map(out))
            }
            7 if (20..=23).contains(&info) => Some(Cbor::Simple(info)),
            _ => None,
        }
    }

    fn get(&self, key: &Cbor) -> Option<&Cbor> {
        match self {
            Cbor::Map(m) => m.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }
    fn int(&self, key: i64) -> Option<i64> {
        match self.get(&Cbor::Int(key))? {
            Cbor::Int(n) => Some(*n),
            _ => None,
        }
    }
    fn bytes(&self, key: i64) -> Option<&[u8]> {
        match self.get(&Cbor::Int(key))? {
            Cbor::Bytes(b) => Some(b),
            _ => None,
        }
    }
}

// ---------- keys and signatures ----------

/// A passkey's public key, read from its COSE form.
#[derive(Debug)]
pub enum Key {
    /// ECDSA P-256 with SHA-256 (COSE -7): phones, security keys, most passkeys.
    Es256(p256::ecdsa::VerifyingKey),
    /// RSA PKCS#1 v1.5 with SHA-256 (COSE -257): Windows Hello on many PCs.
    Rs256(rsa::RsaPublicKey),
}

impl Key {
    pub fn from_cose(cose: &Cbor) -> Result<Key, &'static str> {
        match (cose.int(1), cose.int(3)) {
            (Some(2), Some(-7)) => {
                if cose.int(-1) != Some(1) {
                    return Err("not a P-256 key");
                }
                let (x, y) = (cose.bytes(-2).ok_or("key has no x")?, cose.bytes(-3).ok_or("key has no y")?);
                if x.len() != 32 || y.len() != 32 {
                    return Err("bad key size");
                }
                let mut sec1 = [4u8; 65];
                sec1[1..33].copy_from_slice(x);
                sec1[33..].copy_from_slice(y);
                // Refuses a point that is not on the curve.
                p256::ecdsa::VerifyingKey::from_sec1_bytes(&sec1).map(Key::Es256).map_err(|_| "key is not on the curve")
            }
            (Some(3), Some(-257)) => {
                let (n, e) = (cose.bytes(-1).ok_or("key has no n")?, cose.bytes(-2).ok_or("key has no e")?);
                let n = rsa::BigUint::from_bytes_be(n);
                if n.bits() < 2048 {
                    return Err("RSA key is too short");
                }
                rsa::RsaPublicKey::new(n, rsa::BigUint::from_bytes_be(e)).map(Key::Rs256).map_err(|_| "bad RSA key")
            }
            _ => Err("unsupported key type"),
        }
    }

    pub fn alg(&self) -> i64 {
        match self {
            Key::Es256(_) => -7,
            Key::Rs256(_) => -257,
        }
    }

    /// True when `sig` is this key's signature over `msg`.
    pub fn verify(&self, msg: &[u8], sig: &[u8]) -> bool {
        match self {
            Key::Es256(key) => {
                use p256::ecdsa::signature::Verifier;
                let Some((r, s)) = der_pair(sig) else { return false };
                match p256::ecdsa::Signature::from_scalars(r, s) {
                    Ok(sig) => key.verify(msg, &sig).is_ok(),
                    Err(_) => false,
                }
            }
            Key::Rs256(key) => key.verify(rsa::Pkcs1v15Sign::new::<Sha256>(), &sha256(msg), sig).is_ok(),
        }
    }
}

/// Reads an ECDSA signature in ASN.1 DER: SEQUENCE { INTEGER r, INTEGER s }.
fn der_pair(der: &[u8]) -> Option<([u8; 32], [u8; 32])> {
    fn int(b: &[u8]) -> Option<([u8; 32], &[u8])> {
        let (&tag, rest) = b.split_first()?;
        let (&len, rest) = rest.split_first()?;
        let len = len as usize;
        if tag != 0x02 || len == 0 || len > 33 || rest.len() < len {
            return None;
        }
        let (mut num, rest) = rest.split_at(len);
        if num.len() == 33 {
            if num[0] != 0 {
                return None;
            }
            num = &num[1..];
        }
        let mut out = [0u8; 32];
        out[32 - num.len()..].copy_from_slice(num);
        Some((out, rest))
    }
    let (&tag, rest) = der.split_first()?;
    let (&len, rest) = rest.split_first()?;
    if tag != 0x30 || len as usize != rest.len() || len >= 0x80 {
        return None;
    }
    let (r, rest) = int(rest)?;
    let (s, rest) = int(rest)?;
    rest.is_empty().then_some((r, s))
}

// ---------- authenticator data ----------

#[derive(Debug)]
pub struct AuthData {
    pub rp_hash: [u8; 32],
    pub flags: u8,
    pub count: u32,
    /// Present on registration: the new credential's id and its COSE key bytes.
    pub cred: Option<(Vec<u8>, Vec<u8>)>,
}

impl AuthData {
    pub fn parse(b: &[u8]) -> Result<AuthData, &'static str> {
        if b.len() < 37 {
            return Err("authenticator data is too short");
        }
        let mut out = AuthData {
            rp_hash: b[..32].try_into().unwrap(),
            flags: b[32],
            count: u32::from_be_bytes(b[33..37].try_into().unwrap()),
            cred: None,
        };
        if out.flags & FLAG_AT != 0 {
            let rest = &b[37..];
            if rest.len() < 18 {
                return Err("credential data is too short");
            }
            let id_len = u16::from_be_bytes([rest[16], rest[17]]) as usize;
            if id_len == 0 || id_len > 1023 || rest.len() < 18 + id_len {
                return Err("bad credential id length");
            }
            let id = rest[18..18 + id_len].to_vec();
            let key = &rest[18 + id_len..];
            let (_, used) = Cbor::read(key).ok_or("credential key is not valid CBOR")?;
            out.cred = Some((id, key[..used].to_vec()));
        }
        Ok(out)
    }
}

/// Pulls `authData` out of a registration's attestation object.
pub fn attested_auth_data(attestation_object: &[u8]) -> Result<Vec<u8>, &'static str> {
    let (obj, _) = Cbor::read(attestation_object).ok_or("attestation is not valid CBOR")?;
    match obj.get(&Cbor::Text("authData".into())) {
        Some(Cbor::Bytes(b)) => Ok(b.clone()),
        _ => Err("attestation has no authData"),
    }
}

#[derive(Deserialize)]
struct ClientData {
    #[serde(rename = "type")]
    kind: String,
    challenge: String,
    origin: String,
    #[serde(rename = "crossOrigin", default)]
    cross_origin: bool,
}

// ---------- stored state ----------

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Passkey {
    /// Credential id, base64url.
    pub id: String,
    pub name: String,
    /// The site it belongs to; a passkey only works on the address it was made on.
    pub rp_id: String,
    pub alg: i64,
    /// Public key (COSE), base64url.
    pub cose: String,
    pub sign_count: u32,
    pub created: u64,
    pub last_used: u64,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct KeyFile {
    #[serde(default)]
    user_handle: String,
    #[serde(default)]
    passkeys: Vec<Passkey>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Session {
    /// The passkey that signed in; `None` for a token login on this computer.
    cred: Option<String>,
    created: u64,
    expires: u64,
}

type Stamp = Option<(SystemTime, u64)>;

fn stamp(path: &Path) -> Stamp {
    let m = std::fs::metadata(path).ok()?;
    Some((m.modified().ok()?, m.len()))
}

pub fn passkeys_path(dir: &Path) -> PathBuf {
    dir.join("passkeys.json")
}
pub fn sessions_path(dir: &Path) -> PathBuf {
    dir.join("sessions.json")
}

fn load<T: Default + for<'de> Deserialize<'de>>(path: &Path) -> T {
    match std::fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_else(|e| {
            // The next save replaces this file, so keep what was in it.
            let kept = path.with_extension("json.unreadable");
            let _ = std::fs::copy(path, &kept);
            eprintln!("could not read {}: {e}. Kept a copy as {}", path.display(), kept.display());
            T::default()
        }),
        Err(_) => T::default(),
    }
}

/// Writes through a temporary file, so a crash never leaves half a file.
fn save<T: Serialize>(path: &Path, value: &T) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_vec_pretty(value)?)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600));
    }
    std::fs::rename(&tmp, path)
}

/// Signs every device out. Used by `arqab new-token`; a running app notices within a second.
pub fn revoke_sessions(dir: &Path) -> std::io::Result<()> {
    match std::fs::remove_file(sessions_path(dir)) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

pub fn list_passkeys(dir: &Path) -> Vec<Passkey> {
    load::<KeyFile>(&passkeys_path(dir)).passkeys
}

/// Removes passkeys whose name matches or whose id starts with `which`. Returns what was removed.
/// Sessions opened with a removed passkey stop working.
pub fn remove_passkey(dir: &Path, which: &str) -> std::io::Result<Vec<Passkey>> {
    let path = passkeys_path(dir);
    let mut file: KeyFile = load(&path);
    let hit = |p: &Passkey| !which.is_empty() && (p.name.eq_ignore_ascii_case(which) || p.id.starts_with(which));
    let removed: Vec<Passkey> = file.passkeys.iter().filter(|p| hit(p)).cloned().collect();
    if !removed.is_empty() {
        file.passkeys.retain(|p| !hit(p));
        save(&path, &file)?;
    }
    Ok(removed)
}

// ---------- the gate ----------

/// One address Arqab may be opened at, and the passkey site id that goes with it.
#[derive(Debug, Clone)]
struct Site {
    origin: String,
    rp_id: String,
}

fn site(origin: &str) -> Option<Site> {
    let origin = origin.trim().trim_end_matches('/').to_ascii_lowercase();
    let (scheme, rest) = origin.split_once("://")?;
    let host = rest.rsplit_once(':').filter(|(_, p)| p.chars().all(|c| c.is_ascii_digit())).map_or(rest, |(h, _)| h);
    let plain = !host.is_empty() && host.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-');
    // Browsers only offer passkeys on https, or on plain http for localhost.
    let secure = scheme == "https" || (scheme == "http" && host == "localhost");
    let rp_id = host.to_owned();
    (plain && secure).then_some(Site { rp_id, origin })
}

enum Purpose {
    Register { name: String },
    Login,
}

struct Challenge {
    purpose: Purpose,
    origin: String,
    expires: u64,
}

#[derive(Debug, PartialEq)]
pub enum Deny {
    /// Too many failed attempts from this client.
    Limited,
    /// The request did not come from an address Arqab is served on.
    Origin,
    /// A new passkey was asked for from another device, and nobody allowed that.
    NotHere,
    Bad(&'static str),
}

impl IntoResponse for Deny {
    fn into_response(self) -> Response {
        let (code, msg) = match self {
            Deny::Limited => (StatusCode::TOO_MANY_REQUESTS, "Too many failed attempts. Wait five minutes."),
            Deny::Origin => (StatusCode::FORBIDDEN, "This address is not set up for Arqab (see public_origin in config.toml)."),
            Deny::NotHere => (StatusCode::FORBIDDEN, "New passkeys are only made on the computer Arqab runs on. To add this device, start Arqab there with --open-to-network, add it, then start Arqab again without that."),
            Deny::Bad(m) => (StatusCode::UNAUTHORIZED, m),
        };
        (code, Json(json!({"error": msg}))).into_response()
    }
}

/// Who is asking: used for the "only from this computer" rule and for counting failures.
#[derive(Debug, Clone, PartialEq)]
pub struct Client {
    /// A browser or tool on this computer talking to Arqab directly, not through a tunnel or proxy.
    pub local: bool,
    pub key: String,
}

impl Client {
    pub fn of(headers: &HeaderMap, peer: Option<SocketAddr>) -> Client {
        let text = |name: &str| headers.get(name).and_then(|v| v.to_str().ok()).map(str::trim).filter(|s| !s.is_empty());
        // A tunnel or proxy also connects from 127.0.0.1, so the socket address alone proves
        // nothing. Cloudflare and Vercel always add these headers, and a visitor cannot remove them.
        const FORWARDED: [&str; 8] =
            ["cf-connecting-ip", "cf-ray", "cdn-loop", "x-forwarded-for", "x-forwarded-host", "x-forwarded-proto", "x-real-ip", "forwarded"];
        let forwarded = FORWARDED.iter().any(|h| headers.contains_key(*h));
        let host = text("host").map(|h| h.rsplit_once(':').filter(|(_, p)| p.chars().all(|c| c.is_ascii_digit())).map_or(h, |(h, _)| h));
        let local_host = matches!(host, Some("localhost" | "127.0.0.1" | "[::1]"));
        let loopback = peer.is_some_and(|p| p.ip().is_loopback());
        let key = text("cf-connecting-ip")
            .or_else(|| text("x-forwarded-for").and_then(|v| v.split(',').next()).map(str::trim))
            .map(|s| s.chars().take(64).collect())
            .or_else(|| peer.map(|p| p.ip().to_string()))
            .unwrap_or_else(|| "unknown".into());
        Client { local: loopback && !forwarded && local_host, key }
    }
}

#[derive(Default)]
struct Inner {
    keys: KeyFile,
    keys_stamp: Stamp,
    sessions: HashMap<String, Session>,
    sessions_stamp: Stamp,
    checked: u64,
    challenges: HashMap<String, Challenge>,
    fails: HashMap<String, Vec<u64>>,
}

pub struct Auth {
    token: String,
    sites: Vec<Site>,
    dir: PathBuf,
    /// Whether a device other than this computer may add a passkey.
    other_devices: bool,
    inner: Mutex<Inner>,
}

/// What the browser sends back after `navigator.credentials.create()` / `.get()`. All base64url.
#[derive(Deserialize, Default)]
pub struct Reply {
    #[serde(default)]
    pub id: String,
    #[serde(rename = "clientDataJSON")]
    pub client_data: String,
    #[serde(rename = "attestationObject", default)]
    pub attestation: String,
    #[serde(rename = "authenticatorData", default)]
    pub auth_data: String,
    #[serde(default)]
    pub signature: String,
}

impl Auth {
    /// `public_origin` is the address people open from outside, e.g. `https://arqab.example.com`.
    /// `http://localhost:<port>` always works as well, for this computer.
    pub fn open(token: &str, public_origin: Option<&str>, port: u16, dir: &Path) -> Auth {
        let mut sites = vec![site(&format!("http://localhost:{port}")).expect("localhost is a valid site")];
        if let Some(o) = public_origin.filter(|o| !o.trim().is_empty()) {
            match site(o) {
                Some(s) => sites.push(s),
                None => eprintln!("public_origin {o:?} is ignored: it must look like https://arqab.example.com"),
            }
        }
        let auth = Auth { token: token.to_owned(), sites, dir: dir.to_owned(), other_devices: false, inner: Mutex::new(Inner::default()) };
        drop(auth.lock(0));
        auth
    }

    /// Lets devices other than this computer add a passkey. Off unless asked for.
    pub fn other_devices(mut self, yes: bool) -> Auth {
        self.other_devices = yes;
        self
    }

    /// Asked before the token is looked at, so the answer says nothing about the token.
    fn may_add(&self, client: &Client) -> Result<(), Deny> {
        if client.local || self.other_devices { Ok(()) } else { Err(Deny::NotHere) }
    }

    fn site(&self, origin: &str) -> Result<&Site, Deny> {
        self.sites.iter().find(|s| s.origin == origin).ok_or(Deny::Origin)
    }

    /// Locks the state and picks up changes the CLI made to the files (checked once a second at most).
    fn lock(&self, now: u64) -> std::sync::MutexGuard<'_, Inner> {
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if g.checked == 0 || now != g.checked {
            g.checked = now.max(1);
            let (kp, sp) = (passkeys_path(&self.dir), sessions_path(&self.dir));
            let ks = stamp(&kp);
            if ks != g.keys_stamp {
                g.keys = load(&kp);
                g.keys_stamp = ks;
            }
            let ss = stamp(&sp);
            if ss != g.sessions_stamp {
                g.sessions = load(&sp);
                g.sessions_stamp = ss;
            }
        }
        g
    }

    fn save_keys(&self, g: &mut Inner) -> Result<(), Deny> {
        let path = passkeys_path(&self.dir);
        save(&path, &g.keys).map_err(|_| Deny::Bad("could not save the passkey file"))?;
        g.keys_stamp = stamp(&path);
        Ok(())
    }

    fn save_sessions(&self, g: &mut Inner) -> Result<(), Deny> {
        let path = sessions_path(&self.dir);
        save(&path, &g.sessions).map_err(|_| Deny::Bad("could not save the session file"))?;
        g.sessions_stamp = stamp(&path);
        Ok(())
    }

    fn limited(g: &mut Inner, client: &Client, now: u64) -> bool {
        match g.fails.get_mut(&client.key) {
            Some(v) => {
                v.retain(|t| t + FAIL_WINDOW_SECS > now);
                v.len() >= MAX_FAILS
            }
            None => false,
        }
    }

    fn fail(g: &mut Inner, client: &Client, now: u64, why: &'static str) -> Deny {
        if g.fails.len() >= MAX_FAIL_KEYS && !g.fails.contains_key(&client.key) {
            g.fails.retain(|_, v| v.iter().any(|t| t + FAIL_WINDOW_SECS > now));
            if g.fails.len() >= MAX_FAIL_KEYS {
                return Deny::Limited;
            }
        }
        g.fails.entry(client.key.clone()).or_default().push(now);
        Deny::Bad(why)
    }

    fn challenge(g: &mut Inner, purpose: Purpose, origin: &str, now: u64) -> String {
        g.challenges.retain(|_, c| c.expires > now);
        while g.challenges.len() >= MAX_CHALLENGES {
            let oldest = g.challenges.iter().min_by_key(|(_, c)| c.expires).map(|(k, _)| k.clone());
            match oldest {
                Some(k) => g.challenges.remove(&k),
                None => break,
            };
        }
        let c = random_b64(32);
        g.challenges.insert(c.clone(), Challenge { purpose, origin: origin.to_owned(), expires: now + CHALLENGE_SECS });
        c
    }

    fn new_session(&self, g: &mut Inner, cred: Option<String>, now: u64) -> Result<String, Deny> {
        let id = random_b64(32);
        g.sessions.retain(|_, s| s.expires > now);
        g.sessions.insert(hex(&sha256(id.as_bytes())), Session { cred, created: now, expires: now + SESSION_SECS });
        self.save_sessions(g)?;
        Ok(id)
    }

    /// Step 1 of adding a passkey. Needs the token.
    pub fn register_begin(&self, origin: &str, token: &str, name: &str, client: &Client, now: u64) -> Result<Value, Deny> {
        let site = self.site(origin)?;
        self.may_add(client)?;
        let mut g = self.lock(now);
        if Self::limited(&mut g, client, now) {
            return Err(Deny::Limited);
        }
        if self.token.is_empty() || !same(token.trim(), &self.token) {
            return Err(Self::fail(&mut g, client, now, "Wrong token"));
        }
        if g.keys.user_handle.is_empty() {
            g.keys.user_handle = random_b64(16);
            self.save_keys(&mut g)?;
        }
        let name: String = name.trim().chars().filter(|c| !c.is_control()).take(40).collect();
        let name = if name.is_empty() { "Passkey".to_owned() } else { name };
        let challenge = Self::challenge(&mut g, Purpose::Register { name }, &site.origin, now);
        let exclude: Vec<Value> =
            g.keys.passkeys.iter().filter(|p| p.rp_id == site.rp_id).map(|p| json!({"type": "public-key", "id": p.id})).collect();
        Ok(json!({
            "challenge": challenge,
            "rp": {"id": site.rp_id, "name": "Arqab"},
            "user": {"id": g.keys.user_handle, "name": "arqab", "displayName": "Arqab"},
            "pubKeyCredParams": [{"type": "public-key", "alg": -7}, {"type": "public-key", "alg": -257}],
            "timeout": CHALLENGE_SECS * 1000,
            "attestation": "none",
            "authenticatorSelection": {"residentKey": "required", "requireResidentKey": true, "userVerification": "required"},
            "excludeCredentials": exclude,
        }))
    }

    /// Checks the browser's client data and uses up the challenge it names.
    fn take_challenge(g: &mut Inner, reply: &Reply, kind: &str, now: u64) -> Result<(Vec<u8>, Challenge), &'static str> {
        let raw = B64.decode(&reply.client_data).map_err(|_| "client data is not base64url")?;
        let cd: ClientData = serde_json::from_slice(&raw).map_err(|_| "client data is not valid")?;
        // Removed whatever happens next, so a challenge can never be used twice.
        let ch = g.challenges.remove(&cd.challenge).ok_or("unknown or already used challenge")?;
        if ch.expires <= now {
            return Err("the challenge has expired; try again");
        }
        if cd.kind != kind {
            return Err("wrong kind of client data");
        }
        if cd.origin != ch.origin || cd.cross_origin {
            return Err("the request came from a different address");
        }
        Ok((raw, ch))
    }

    /// Step 2 of adding a passkey: checks what the authenticator made and stores its public key.
    pub fn register_finish(&self, reply: &Reply, client: &Client, now: u64) -> Result<Passkey, Deny> {
        self.may_add(client)?;
        let mut g = self.lock(now);
        if Self::limited(&mut g, client, now) {
            return Err(Deny::Limited);
        }
        match self.register_check(&mut g, reply, now) {
            Ok(p) => {
                g.keys.passkeys.push(p.clone());
                self.save_keys(&mut g)?;
                Ok(p)
            }
            Err(why) => Err(Self::fail(&mut g, client, now, why)),
        }
    }

    fn register_check(&self, g: &mut Inner, reply: &Reply, now: u64) -> Result<Passkey, &'static str> {
        let (_, ch) = Self::take_challenge(g, reply, "webauthn.create", now)?;
        let Purpose::Register { name } = ch.purpose else { return Err("that challenge was not for a new passkey") };
        let site = self.sites.iter().find(|s| s.origin == ch.origin).ok_or("unknown address")?;
        let att = B64.decode(&reply.attestation).map_err(|_| "attestation is not base64url")?;
        let ad = AuthData::parse(&attested_auth_data(&att)?)?;
        if ad.rp_hash != sha256(site.rp_id.as_bytes()) {
            return Err("the passkey was made for a different site");
        }
        if ad.flags & FLAG_UP == 0 || ad.flags & FLAG_UV == 0 {
            return Err("the device did not verify you (PIN, face or fingerprint is required)");
        }
        let (id, cose) = ad.cred.ok_or("no credential in the reply")?;
        let (cbor, _) = Cbor::read(&cose).ok_or("credential key is not valid CBOR")?;
        let key = Key::from_cose(&cbor)?;
        let id = B64.encode(id);
        if g.keys.passkeys.iter().any(|p| p.id == id) {
            return Err("this passkey is already registered");
        }
        Ok(Passkey { id, name, rp_id: site.rp_id.clone(), alg: key.alg(), cose: B64.encode(cose), sign_count: ad.count, created: now, last_used: 0 })
    }

    /// Step 1 of signing in. Anyone may ask; the answer holds nothing secret.
    pub fn login_begin(&self, origin: &str, client: &Client, now: u64) -> Result<Value, Deny> {
        let site = self.site(origin)?;
        let mut g = self.lock(now);
        if Self::limited(&mut g, client, now) {
            return Err(Deny::Limited);
        }
        let challenge = Self::challenge(&mut g, Purpose::Login, &site.origin, now);
        // No credential list: the device offers the passkeys it holds for this site.
        Ok(json!({"challenge": challenge, "rpId": site.rp_id, "timeout": CHALLENGE_SECS * 1000, "userVerification": "required", "allowCredentials": []}))
    }

    /// Step 2 of signing in. Returns the new session id (the cookie value).
    pub fn login_finish(&self, reply: &Reply, client: &Client, now: u64) -> Result<String, Deny> {
        let mut g = self.lock(now);
        if Self::limited(&mut g, client, now) {
            return Err(Deny::Limited);
        }
        match self.login_check(&mut g, reply, now) {
            Ok(cred) => {
                self.save_keys(&mut g)?;
                g.fails.remove(&client.key);
                self.new_session(&mut g, Some(cred), now)
            }
            Err(why) => Err(Self::fail(&mut g, client, now, why)),
        }
    }

    fn login_check(&self, g: &mut Inner, reply: &Reply, now: u64) -> Result<String, &'static str> {
        let (client_data, ch) = Self::take_challenge(g, reply, "webauthn.get", now)?;
        if !matches!(ch.purpose, Purpose::Login) {
            return Err("that challenge was not for signing in");
        }
        let site = self.sites.iter().find(|s| s.origin == ch.origin).ok_or("unknown address")?;
        let pk = g.keys.passkeys.iter_mut().find(|p| p.id == reply.id).ok_or("unknown passkey")?;
        if pk.rp_id != site.rp_id {
            return Err("this passkey belongs to a different address");
        }
        let raw = B64.decode(&reply.auth_data).map_err(|_| "authenticator data is not base64url")?;
        let sig = B64.decode(&reply.signature).map_err(|_| "signature is not base64url")?;
        let ad = AuthData::parse(&raw)?;
        if ad.rp_hash != sha256(site.rp_id.as_bytes()) {
            return Err("the passkey answered for a different site");
        }
        if ad.flags & FLAG_UP == 0 || ad.flags & FLAG_UV == 0 {
            return Err("the device did not verify you (PIN, face or fingerprint is required)");
        }
        let cose = B64.decode(&pk.cose).map_err(|_| "stored key is damaged")?;
        let key = Key::from_cose(&Cbor::read(&cose).ok_or("stored key is damaged")?.0)?;
        let mut signed = raw.clone();
        signed.extend_from_slice(&sha256(&client_data));
        if !key.verify(&signed, &sig) {
            return Err("the signature is not valid");
        }
        // A counter that stands still or goes back means the passkey was copied.
        // Passkeys that sync (iCloud, Google) always report 0 and are exempt.
        if (ad.count != 0 || pk.sign_count != 0) && ad.count <= pk.sign_count {
            eprintln!("passkey {:?}: counter went from {} to {}; refused as a possible copy", pk.name, pk.sign_count, ad.count);
            return Err("this passkey's counter went backwards; it may have been copied");
        }
        pk.sign_count = ad.count;
        pk.last_used = now;
        Ok(pk.id.clone())
    }

    /// Recovery: sign in with the token. Only from this computer.
    pub fn token_login(&self, token: &str, client: &Client, now: u64) -> Result<String, Deny> {
        if !client.local {
            return Err(Deny::Bad("The token only signs in on the computer Arqab runs on. Use a passkey here."));
        }
        let mut g = self.lock(now);
        if Self::limited(&mut g, client, now) {
            return Err(Deny::Limited);
        }
        if self.token.is_empty() || !same(token.trim(), &self.token) {
            return Err(Self::fail(&mut g, client, now, "Wrong token"));
        }
        self.new_session(&mut g, None, now)
    }

    /// The token sent as `Authorization: Bearer`, for scripts and agents on this computer.
    pub fn bearer_ok(&self, token: &str, client: &Client) -> bool {
        client.local && !self.token.is_empty() && same(token, &self.token)
    }

    pub fn session_ok(&self, id: &str, now: u64) -> bool {
        let g = self.lock(now);
        match g.sessions.get(&hex(&sha256(id.as_bytes()))) {
            Some(s) if s.expires > now => match &s.cred {
                Some(c) => g.keys.passkeys.iter().any(|p| &p.id == c),
                None => true,
            },
            _ => false,
        }
    }

    pub fn logout(&self, id: &str, now: u64) {
        let mut g = self.lock(now);
        if g.sessions.remove(&hex(&sha256(id.as_bytes()))).is_some() {
            let _ = self.save_sessions(&mut g);
        }
    }

    /// True when the request carries a live session, or the token from this computer.
    pub fn allows(&self, headers: &HeaderMap, peer: Option<SocketAddr>) -> bool {
        if let Some(id) = cookie(headers, SESSION_COOKIE) {
            if self.session_ok(id, now()) {
                return true;
            }
        }
        let bearer = headers.get(header::AUTHORIZATION).and_then(|v| v.to_str().ok()).and_then(|v| v.strip_prefix("Bearer "));
        bearer.is_some_and(|t| self.bearer_ok(t, &Client::of(headers, peer)))
    }
}

// ---------- HTTP ----------

pub type Gate = Arc<Auth>;

fn cookie<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|c| c.split(';'))
        .find_map(|p| p.trim().strip_prefix(name)?.strip_prefix('='))
}

pub fn session_cookie(id: &str) -> String {
    format!("{SESSION_COOKIE}={id}; Path=/; HttpOnly; Secure; SameSite=Strict; Max-Age={SESSION_SECS}")
}

fn clear_cookie() -> String {
    format!("{SESSION_COOKIE}=; Path=/; HttpOnly; Secure; SameSite=Strict; Max-Age=0")
}

fn peer(req: &Request) -> Option<SocketAddr> {
    req.extensions().get::<ConnectInfo<SocketAddr>>().map(|c| c.0)
}

/// True when this request may see the app. Used for the front page and the API.
pub fn signed_in(gate: &Auth, req: &Request) -> bool {
    gate.allows(req.headers(), peer(req))
}

/// Middleware for `/api`: a session cookie, or the token from this computer.
pub async fn require(State(gate): State<Gate>, req: Request, next: Next) -> Response {
    if signed_in(&gate, &req) {
        next.run(req).await
    } else {
        (StatusCode::UNAUTHORIZED, Json(json!({"error": "sign in required", "login": "/login"}))).into_response()
    }
}

/// The sign-in page and its endpoints. None of them need a session.
pub fn routes<S: Clone + Send + Sync + 'static>(gate: Gate) -> Router<S> {
    Router::new()
        .route("/login", get(login_page))
        .route("/auth/register/begin", post(register_begin))
        .route("/auth/register/finish", post(register_finish))
        .route("/auth/login/begin", post(login_begin))
        .route("/auth/login/finish", post(login_finish))
        .route("/auth/logout", post(logout))
        .with_state(gate)
}

/// `/login` shows the sign-in page; `/login?token=...` is the recovery link from `arqab info --show-key`.
async fn login_page(State(gate): State<Gate>, req: Request) -> Response {
    let token = req.uri().query().and_then(|q| q.split('&').find_map(|p| p.strip_prefix("token=")));
    // Another website sending the browser here with wrong tokens would lock you out for five minutes.
    let sent_by_a_site = req.headers().get("sec-fetch-site").is_some_and(|v| v != "none" && v != "same-origin");
    if let Some(token) = token.filter(|_| !sent_by_a_site) {
        let client = Client::of(req.headers(), peer(&req));
        return match gate.token_login(token, &client, now()) {
            Ok(id) => ([(header::SET_COOKIE, session_cookie(&id))], Redirect::to("/")).into_response(),
            Err(e) => e.into_response(),
        };
    }
    Response::builder()
        .header(header::CONTENT_TYPE, "text/html; charset=utf-8")
        .header(header::CACHE_CONTROL, "no-store")
        .header("X-Content-Type-Options", "nosniff")
        .header("X-Frame-Options", "DENY")
        .header("Referrer-Policy", "no-referrer")
        .header("Content-Security-Policy", "default-src 'self'; style-src 'self' 'unsafe-inline'; frame-ancestors 'none'; base-uri 'none'; form-action 'self'")
        .body(Body::from(include_str!("../ui/login.html")))
        .unwrap()
}

struct Call<T> {
    origin: String,
    client: Client,
    body: T,
}

/// Reads a small JSON body. The `Origin` header must be one of Arqab's own addresses,
/// which also stops other sites from posting here.
async fn call<T: for<'de> Deserialize<'de>>(req: Request) -> Result<Call<T>, Response> {
    let client = Client::of(req.headers(), peer(&req));
    let origin = req.headers().get(header::ORIGIN).and_then(|v| v.to_str().ok()).unwrap_or("").to_ascii_lowercase();
    let bytes = axum::body::to_bytes(req.into_body(), MAX_BODY).await.map_err(|_| StatusCode::PAYLOAD_TOO_LARGE.into_response())?;
    let body = serde_json::from_slice(&bytes).map_err(|_| (StatusCode::BAD_REQUEST, Json(json!({"error": "bad request"}))).into_response())?;
    Ok(Call { origin, client, body })
}

#[derive(Deserialize)]
struct RegisterBody {
    token: String,
    #[serde(default)]
    name: String,
}

async fn register_begin(State(gate): State<Gate>, req: Request) -> Response {
    let c: Call<RegisterBody> = match call(req).await {
        Ok(c) => c,
        Err(r) => return r,
    };
    match gate.register_begin(&c.origin, &c.body.token, &c.body.name, &c.client, now()) {
        Ok(v) => Json(v).into_response(),
        Err(e) => e.into_response(),
    }
}

async fn register_finish(State(gate): State<Gate>, req: Request) -> Response {
    let c: Call<Reply> = match call(req).await {
        Ok(c) => c,
        Err(r) => return r,
    };
    if gate.site(&c.origin).is_err() {
        return Deny::Origin.into_response();
    }
    match gate.register_finish(&c.body, &c.client, now()) {
        Ok(p) => Json(json!({"ok": true, "name": p.name})).into_response(),
        Err(e) => e.into_response(),
    }
}

async fn login_begin(State(gate): State<Gate>, req: Request) -> Response {
    let c: Call<Value> = match call(req).await {
        Ok(c) => c,
        Err(r) => return r,
    };
    match gate.login_begin(&c.origin, &c.client, now()) {
        Ok(v) => Json(v).into_response(),
        Err(e) => e.into_response(),
    }
}

async fn login_finish(State(gate): State<Gate>, req: Request) -> Response {
    let c: Call<Reply> = match call(req).await {
        Ok(c) => c,
        Err(r) => return r,
    };
    if gate.site(&c.origin).is_err() {
        return Deny::Origin.into_response();
    }
    match gate.login_finish(&c.body, &c.client, now()) {
        Ok(id) => ([(header::SET_COOKIE, session_cookie(&id))], Json(json!({"ok": true}))).into_response(),
        Err(e) => e.into_response(),
    }
}

async fn logout(State(gate): State<Gate>, req: Request) -> Response {
    if let Some(id) = cookie(req.headers(), SESSION_COOKIE) {
        gate.logout(id, now());
    }
    ([(header::SET_COOKIE, clear_cookie())], Json(json!({"ok": true}))).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;
    use p256::ecdsa::{signature::Signer, SigningKey};
    use std::sync::atomic::{AtomicU32, Ordering};

    const TOKEN: &str = "0123456789abcdef0123456789abcdef0123456789abcdef";
    const LOCAL: &str = "http://localhost:7777";
    const PUBLIC: &str = "https://arqab.example.com";
    const T0: u64 = 1_800_000_000;

    // ----- helpers: a temp folder, a CBOR writer, and a software passkey -----

    fn dir() -> PathBuf {
        static N: AtomicU32 = AtomicU32::new(0);
        let d = std::env::temp_dir().join(format!("arqab-auth-{}-{}", std::process::id(), N.fetch_add(1, Ordering::SeqCst)));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn gate() -> (Auth, PathBuf) {
        let d = dir();
        (Auth::open(TOKEN, Some(PUBLIC), 7777, &d).other_devices(true), d)
    }

    fn unhex(s: &str) -> Vec<u8> {
        (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
    }

    fn head(major: u8, n: usize) -> Vec<u8> {
        match n {
            0..=23 => vec![major << 5 | n as u8],
            24..=255 => vec![major << 5 | 24, n as u8],
            _ => vec![major << 5 | 25, (n >> 8) as u8, n as u8],
        }
    }
    fn c_int(n: i64) -> Vec<u8> {
        if n >= 0 { head(0, n as usize) } else { head(1, (-1 - n) as usize) }
    }
    fn c_bytes(b: &[u8]) -> Vec<u8> {
        [head(2, b.len()), b.to_vec()].concat()
    }
    fn c_text(s: &str) -> Vec<u8> {
        [head(3, s.len()), s.as_bytes().to_vec()].concat()
    }
    fn c_map(pairs: &[(Vec<u8>, Vec<u8>)]) -> Vec<u8> {
        let mut out = head(5, pairs.len());
        for (k, v) in pairs {
            out.extend_from_slice(k);
            out.extend_from_slice(v);
        }
        out
    }

    fn cose_es256(x: &[u8], y: &[u8]) -> Vec<u8> {
        c_map(&[(c_int(1), c_int(2)), (c_int(3), c_int(-7)), (c_int(-1), c_int(1)), (c_int(-2), c_bytes(x)), (c_int(-3), c_bytes(y))])
    }
    fn cose_rs256(n: &[u8], e: &[u8]) -> Vec<u8> {
        c_map(&[(c_int(1), c_int(3)), (c_int(3), c_int(-257)), (c_int(-1), c_bytes(n)), (c_int(-2), c_bytes(e))])
    }
    fn key(cose: &[u8]) -> Result<Key, &'static str> {
        Key::from_cose(&Cbor::read(cose).unwrap().0)
    }

    fn der(r: &[u8], s: &[u8]) -> Vec<u8> {
        fn int(n: &[u8]) -> Vec<u8> {
            let n: Vec<u8> = n.iter().copied().skip_while(|b| *b == 0).collect();
            let n = if n.first().is_none_or(|b| b & 0x80 != 0) { [vec![0], n].concat() } else { n };
            [vec![0x02, n.len() as u8], n].concat()
        }
        let body = [int(r), int(s)].concat();
        [vec![0x30, body.len() as u8], body].concat()
    }

    fn auth_data(rp_id: &str, flags: u8, count: u32, cred: Option<(&[u8], &[u8])>) -> Vec<u8> {
        let mut out = sha256(rp_id.as_bytes()).to_vec();
        out.push(flags | if cred.is_some() { FLAG_AT } else { 0 });
        out.extend_from_slice(&count.to_be_bytes());
        if let Some((id, cose)) = cred {
            out.extend_from_slice(&[0u8; 16]);
            out.extend_from_slice(&(id.len() as u16).to_be_bytes());
            out.extend_from_slice(id);
            out.extend_from_slice(cose);
        }
        out
    }

    fn client_data(kind: &str, challenge: &str, origin: &str) -> String {
        B64.encode(json!({"type": kind, "challenge": challenge, "origin": origin, "crossOrigin": false}).to_string())
    }

    /// A passkey held in software, standing in for a phone or a security key.
    struct Device {
        key: SigningKey,
        id: Vec<u8>,
        rp_id: String,
        origin: String,
        flags: u8,
    }

    impl Device {
        fn new(seed: u8, origin: &str) -> Device {
            let rp_id = site(origin).unwrap().rp_id;
            Device { key: SigningKey::from_slice(&[seed; 32]).unwrap(), id: vec![seed; 20], rp_id, origin: origin.into(), flags: FLAG_UP | FLAG_UV }
        }
        fn cose(&self) -> Vec<u8> {
            let p = self.key.verifying_key().to_encoded_point(false);
            cose_es256(p.x().unwrap(), p.y().unwrap())
        }
        fn create(&self, challenge: &str, count: u32) -> Reply {
            let ad = auth_data(&self.rp_id, self.flags, count, Some((&self.id, &self.cose())));
            let att = c_map(&[(c_text("fmt"), c_text("none")), (c_text("attStmt"), c_map(&[])), (c_text("authData"), c_bytes(&ad))]);
            Reply { id: B64.encode(&self.id), client_data: client_data("webauthn.create", challenge, &self.origin), attestation: B64.encode(att), ..Reply::default() }
        }
        fn get(&self, challenge: &str, count: u32) -> Reply {
            let ad = auth_data(&self.rp_id, self.flags, count, None);
            let cd = client_data("webauthn.get", challenge, &self.origin);
            let signed = [ad.clone(), sha256(&B64.decode(&cd).unwrap()).to_vec()].concat();
            let sig: p256::ecdsa::Signature = self.key.sign(&signed);
            let sig = sig.to_bytes();
            Reply { id: B64.encode(&self.id), client_data: cd, auth_data: B64.encode(ad), signature: B64.encode(der(&sig[..32], &sig[32..])), ..Reply::default() }
        }
    }

    fn outside() -> Client {
        Client { local: false, key: "203.0.113.9".into() }
    }
    fn challenge_of(v: &Value) -> String {
        v["challenge"].as_str().unwrap().to_owned()
    }
    fn enroll(a: &Auth, d: &Device, count: u32) -> Passkey {
        let opts = a.register_begin(&d.origin, TOKEN, "Phone", &outside(), T0).unwrap();
        a.register_finish(&d.create(&challenge_of(&opts), count), &outside(), T0).unwrap()
    }
    fn sign_in(a: &Auth, d: &Device, count: u32, now: u64) -> Result<String, Deny> {
        let opts = a.login_begin(&d.origin, &outside(), now).unwrap();
        a.login_finish(&d.get(&challenge_of(&opts), count), &outside(), now)
    }

    // ----- parsing -----

    #[test]
    fn cbor_reads_what_authenticators_send() {
        let bytes = c_map(&[(c_int(1), c_int(2)), (c_int(3), c_int(-257)), (c_int(-2), c_bytes(&[9; 300])), (c_text("fmt"), c_text("none"))]);
        let (v, used) = Cbor::read(&[bytes.clone(), vec![0xff]].concat()).unwrap();
        assert_eq!(used, bytes.len(), "stops at the end of the value");
        assert_eq!((v.int(1), v.int(3)), (Some(2), Some(-257)));
        assert_eq!(v.bytes(-2).unwrap().len(), 300);
        assert_eq!(v.get(&Cbor::Text("fmt".into())), Some(&Cbor::Text("none".into())));
        assert_eq!(Cbor::read(&[0x82, 0x01, 0xf5]).unwrap().0, Cbor::Array(vec![Cbor::Int(1), Cbor::Simple(21)]));
        assert_eq!(Cbor::read(&[0x38, 0x63]).unwrap().0, Cbor::Int(-100));
    }

    #[test]
    fn cbor_refuses_damaged_or_hostile_input() {
        assert!(Cbor::read(&[]).is_none());
        assert!(Cbor::read(&[0x58, 0x20, 1, 2]).is_none(), "byte string longer than the input");
        assert!(Cbor::read(&[0x5f, 0x41, 0x00, 0xff]).is_none(), "indefinite length");
        assert!(Cbor::read(&[0x9b, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff]).is_none(), "array claiming 2^64 items");
        assert!(Cbor::read(&[0xbb, 0, 0, 0, 1, 0, 0, 0, 0]).is_none(), "map claiming 2^32 pairs");
        assert!(Cbor::read(&[0xc0, 0x60]).is_none(), "tags");
        assert!(Cbor::read(&[0xfb, 0, 0, 0, 0, 0, 0, 0, 0]).is_none(), "floats");
        assert!(Cbor::read(&[0x81; 64]).is_none(), "nesting too deep");
        assert!(Cbor::read(&[0x62, 0xff, 0xfe]).is_none(), "text that is not UTF-8");
    }

    #[test]
    fn auth_data_is_parsed() {
        let cose = cose_es256(&[1; 32], &[2; 32]);
        let mut raw = auth_data("localhost", FLAG_UP | FLAG_UV, 7, Some((&[5; 16], &cose)));
        raw.extend_from_slice(&c_map(&[(c_text("credProtect"), c_int(2))])); // extensions may follow the key
        let ad = AuthData::parse(&raw).unwrap();
        assert_eq!(ad.rp_hash, sha256(b"localhost"));
        assert_eq!((ad.flags, ad.count), (FLAG_UP | FLAG_UV | FLAG_AT, 7));
        assert_eq!(ad.cred, Some((vec![5; 16], cose)));

        let plain = AuthData::parse(&auth_data("localhost", FLAG_UP, 0x0102_0304, None)).unwrap();
        assert_eq!((plain.count, plain.cred), (0x0102_0304, None));

        assert!(AuthData::parse(&raw[..36]).is_err(), "too short");
        assert!(AuthData::parse(&raw[..50]).is_err(), "credential data cut off");
        let mut long_id = raw.clone();
        long_id[53] = 0xff; // credential id length high byte
        assert!(AuthData::parse(&long_id).is_err());
        assert!(attested_auth_data(&c_map(&[(c_text("fmt"), c_text("none"))])).is_err());
    }

    // ----- signatures -----

    /// RFC 6979, appendix A.2.5: P-256, SHA-256, message "sample".
    #[test]
    fn es256_matches_the_rfc_6979_vector() {
        let x = unhex("60fed4ba255a9d31c961eb74c6356d68c049b8923b61fa6ce669622e60f29fb6");
        let y = unhex("7903fe1008b8bc99a41ae9e95628bc64f2f1b20c2d7e9f5177a3c294d4462299");
        let r = unhex("efd48b2aacb6a8fd1140dd9cd45e81d69d2c877b56aaf991c34d0ea84eaf3716");
        let s = unhex("f7cb1c942d657c41d436c7a1b6e29f65f3e900dbb9aff4064dc4ab2f843acda8");
        let k = key(&cose_es256(&x, &y)).unwrap();
        assert_eq!(k.alg(), -7);
        assert!(k.verify(b"sample", &der(&r, &s)));
        assert!(!k.verify(b"sample!", &der(&r, &s)), "another message");
        assert!(!k.verify(b"sample", &der(&s, &r)), "another signature");
        assert!(!k.verify(b"sample", &[r.clone(), s.clone()].concat()), "not DER");
        assert!(!k.verify(b"sample", &[der(&r, &s), vec![0]].concat()), "bytes after the signature");
    }

    const MSG: &[u8] = b"arqab passkey test vector";

    /// Key and signature made with OpenSSL 3.5 (`openssl dgst -sha256 -sign`).
    #[test]
    fn es256_accepts_a_signature_made_by_openssl() {
        let point = unhex("04d072fd41b732ca3118375124ccafd460f5644291572ed3250dd62efac5ab495d4c00ca24d72205dcd46ae51b44063b3998562cf4839d74d2bd09fba250e7713d");
        let sig = unhex("3046022100c7db64fbf01005ccc1393e7ad75cdea7160484b00cafb5bf1795115661e32abc022100dee36e62e1a37e995f42226e0145bf042f9074bffeb493dd084b49560ad96428");
        let k = key(&cose_es256(&point[1..33], &point[33..])).unwrap();
        assert!(k.verify(MSG, &sig));
        assert!(!k.verify(b"arqab passkey test vectoR", &sig));
    }

    const RSA_N: &str = "955e0076ea06565382e3e560f3e4d701ad5655e8c1747b2f65e36036fed70e9ea9f27957579a231d18c052d2de656499410806200e5eb402ff92c776dd75a1f5cbefd99303b7419542dfd23f3179862b4a0685c34cb4b8038909e3b78c8930608fbd9724c840feb34154986ff8cf354a3db4ea5c9f704e1ccc4735b154d62f1eb1f2c4a3686ee9af186638b2d2faa5c1b51fc31f8771ea42e800ee36eadde57a342555632636d7c77c8c1b913f6a3e46b549fba1cdceb4efe88be7f87be37c090a0176eab021f416448bde744e9a70a22fb25759e8a89c805caaeea4a1d9712858f33ab5119645655227cd969aaa5b675f166d685eee62100b4d960423991dbd";

    /// 2048-bit key and PKCS#1 v1.5 signature made with OpenSSL 3.5.
    #[test]
    fn rs256_accepts_a_signature_made_by_openssl() {
        let sig = unhex("7ef8dfa3fd19dba93b4f00fb26ab27113b93ad28b10b61cfb8f49fb1540e37c608a5a3c4cffdf1876bff5cd60f4b84e42e54605ce68cd3a91aebc5fc0039138f86c62723ab56978073f11b10656916a3bcb5a42b2a07999ae0c03bec0900864ea094046a8de443f345c598fc6b0b2ba18ff17f6273094e7a2f9cfaaec9e1695edca939f83f870f3cc1d925ac68122f517b2c88c761528ce226a269fda1b45ac8cdb177604613c03b5c564f83d9202b5a078d69f35be7b2b1d2a4dcc6fd8a8fb380222694fecaaadb6d72bc522c2b1b9a0b642f3987bc8015fdf38c1343ea7b9dbc69aff5b0647818d6525ae6a6ec2b469db2f4c850f76201bc5cfe93c35ae4a1");
        let k = key(&cose_rs256(&unhex(RSA_N), &[1, 0, 1])).unwrap();
        assert_eq!(k.alg(), -257);
        assert!(k.verify(MSG, &sig));
        assert!(!k.verify(b"arqab passkey test vectoR", &sig));
        let mut bad = sig.clone();
        bad[100] ^= 1;
        assert!(!k.verify(MSG, &bad));
    }

    #[test]
    fn weak_or_odd_keys_are_refused() {
        assert_eq!(key(&cose_rs256(&unhex(RSA_N)[..128], &[1, 0, 1])).unwrap_err(), "RSA key is too short");
        assert_eq!(key(&cose_es256(&[1; 32], &[2; 32])).unwrap_err(), "key is not on the curve");
        assert_eq!(key(&cose_es256(&[1; 31], &[2; 32])).unwrap_err(), "bad key size");
        // EdDSA (-8) is not supported, and must not be mistaken for something else.
        assert!(key(&c_map(&[(c_int(1), c_int(1)), (c_int(3), c_int(-8)), (c_int(-1), c_int(6)), (c_int(-2), c_bytes(&[1; 32]))])).is_err());
    }

    // ----- the flow -----

    #[test]
    fn a_passkey_from_another_device_needs_the_flag() {
        let d = dir();
        let here = Client { local: true, key: "127.0.0.1".into() };
        let a = Auth::open(TOKEN, Some(PUBLIC), 7777, &d);
        let phone = Device::new(7, PUBLIC);
        // Refused with the right key and with a wrong one alike, and never counted as a wrong try.
        for token in [TOKEN, "wrong"] {
            for _ in 0..=MAX_FAILS {
                assert_eq!(a.register_begin(PUBLIC, token, "x", &outside(), T0), Err(Deny::NotHere));
            }
        }
        // What was begun on this computer cannot be finished elsewhere.
        let opts = a.register_begin(PUBLIC, TOKEN, "x", &here, T0).unwrap();
        assert_eq!(a.register_finish(&phone.create(&challenge_of(&opts), 0), &outside(), T0).unwrap_err(), Deny::NotHere);
        assert!(list_passkeys(&d).is_empty());
        // On this computer it works, and that passkey may then sign in from outside.
        assert!(a.register_finish(&phone.create(&challenge_of(&opts), 0), &here, T0).is_ok());
        assert!(sign_in(&a, &phone, 0, T0).is_ok());
        // With the flag another device can be added.
        let open = Auth::open(TOKEN, Some(PUBLIC), 7777, &d).other_devices(true);
        enroll(&open, &Device::new(8, PUBLIC), 0);
        assert_eq!(list_passkeys(&d).len(), 2);
    }

    #[test]
    fn a_passkey_is_created_with_the_token_and_then_signs_in() {
        let (a, d) = gate();
        let phone = Device::new(7, PUBLIC);
        let opts = a.register_begin(PUBLIC, TOKEN, "  My phone\n", &outside(), T0).unwrap();
        assert_eq!(opts["rp"]["id"], "arqab.example.com");
        assert_eq!(opts["authenticatorSelection"]["userVerification"], "required");
        let made = a.register_finish(&phone.create(&challenge_of(&opts), 0), &outside(), T0).unwrap();
        assert_eq!((made.name.as_str(), made.rp_id.as_str(), made.alg), ("My phone", "arqab.example.com", -7));

        let login = a.login_begin(PUBLIC, &outside(), T0).unwrap();
        assert_eq!((login["rpId"].as_str(), login["allowCredentials"].as_array().map(Vec::len)), (Some("arqab.example.com"), Some(0)));
        let session = a.login_finish(&phone.get(&challenge_of(&login), 0), &outside(), T0).unwrap();
        assert!(a.session_ok(&session, T0));
        assert!(!a.session_ok("made-up", T0));

        // Stored as a plain file in the data folder, and still there after a restart.
        assert!(passkeys_path(&d).exists());
        assert_eq!(list_passkeys(&d).len(), 1);
        let again = Auth::open(TOKEN, Some(PUBLIC), 7777, &d).other_devices(true);
        assert!(again.session_ok(&session, T0 + 5));
        assert!(sign_in(&again, &phone, 0, T0 + 5).is_ok());
        // The same device is told about its existing passkey instead of making a second one.
        let opts = again.register_begin(PUBLIC, TOKEN, "", &outside(), T0 + 5).unwrap();
        assert_eq!(opts["excludeCredentials"][0]["id"], made.id);
    }

    #[test]
    fn no_passkey_without_the_token() {
        let (a, d) = gate();
        assert_eq!(a.register_begin(PUBLIC, "wrong", "x", &outside(), T0), Err(Deny::Bad("Wrong token")));
        assert_eq!(a.register_begin(PUBLIC, "", "x", &outside(), T0), Err(Deny::Bad("Wrong token")));
        // A sign-in challenge cannot be turned into a registration.
        let phone = Device::new(7, PUBLIC);
        let login = a.login_begin(PUBLIC, &outside(), T0).unwrap();
        assert_eq!(a.register_finish(&phone.create(&challenge_of(&login), 0), &outside(), T0).unwrap_err(), Deny::Bad("that challenge was not for a new passkey"));
        // Nor an invented challenge.
        assert_eq!(a.register_finish(&phone.create("bWFkZS11cA", 0), &outside(), T0).unwrap_err(), Deny::Bad("unknown or already used challenge"));
        assert!(list_passkeys(&d).is_empty());
    }

    #[test]
    fn a_challenge_works_once() {
        let (a, _) = gate();
        let phone = Device::new(7, PUBLIC);
        enroll(&a, &phone, 0);
        let login = a.login_begin(PUBLIC, &outside(), T0).unwrap();
        let reply = phone.get(&challenge_of(&login), 0);
        assert!(a.login_finish(&reply, &outside(), T0).is_ok());
        // The very same, validly signed reply is refused the second time.
        assert_eq!(a.login_finish(&reply, &outside(), T0), Err(Deny::Bad("unknown or already used challenge")));

        // Registration replies cannot be replayed either.
        let other = Device::new(8, PUBLIC);
        let opts = a.register_begin(PUBLIC, TOKEN, "x", &outside(), T0).unwrap();
        let reply = other.create(&challenge_of(&opts), 0);
        assert!(a.register_finish(&reply, &outside(), T0).is_ok());
        assert_eq!(a.register_finish(&reply, &outside(), T0).unwrap_err(), Deny::Bad("unknown or already used challenge"));
    }

    #[test]
    fn a_challenge_expires() {
        let (a, _) = gate();
        let phone = Device::new(7, PUBLIC);
        enroll(&a, &phone, 0);
        let login = a.login_begin(PUBLIC, &outside(), T0).unwrap();
        let reply = phone.get(&challenge_of(&login), 0);
        assert_eq!(a.login_finish(&reply, &outside(), T0 + CHALLENGE_SECS), Err(Deny::Bad("the challenge has expired; try again")));
        let login = a.login_begin(PUBLIC, &outside(), T0).unwrap();
        assert!(a.login_finish(&phone.get(&challenge_of(&login), 0), &outside(), T0 + CHALLENGE_SECS - 1).is_ok());
    }

    #[test]
    fn outstanding_challenges_are_capped() {
        let (a, _) = gate();
        for i in 0..(MAX_CHALLENGES as u64 + 50) {
            a.login_begin(PUBLIC, &outside(), T0 + i % 3).unwrap();
        }
        assert_eq!(a.lock(T0).challenges.len(), MAX_CHALLENGES);
    }

    #[test]
    fn another_origin_is_refused() {
        let (a, _) = gate();
        let phone = Device::new(7, PUBLIC);
        enroll(&a, &phone, 0);
        // A page on another site cannot even start.
        assert_eq!(a.login_begin("https://evil.example.com", &outside(), T0).unwrap_err(), Deny::Origin);
        assert_eq!(a.register_begin("https://arqab.example.com.evil.net", TOKEN, "x", &outside(), T0).unwrap_err(), Deny::Origin);
        assert_eq!(a.login_begin("http://arqab.example.com", &outside(), T0).unwrap_err(), Deny::Origin);

        // A phishing page relays a real challenge: the browser reports the page's own origin.
        let login = a.login_begin(PUBLIC, &outside(), T0).unwrap();
        let mut phished = Device::new(7, PUBLIC);
        phished.origin = "https://arqab.example.com.evil.net".into();
        assert_eq!(a.login_finish(&phished.get(&challenge_of(&login), 0), &outside(), T0), Err(Deny::Bad("the request came from a different address")));

        // A challenge handed out for localhost is not accepted from the public address.
        let login = a.login_begin(LOCAL, &outside(), T0).unwrap();
        assert_eq!(a.login_finish(&phone.get(&challenge_of(&login), 0), &outside(), T0), Err(Deny::Bad("the request came from a different address")));
    }

    #[test]
    fn another_site_id_is_refused() {
        let (a, _) = gate();
        let phone = Device::new(7, PUBLIC);
        enroll(&a, &phone, 0);

        // Right origin in the client data, but the authenticator signed for another site.
        let mut wrong_rp = Device::new(7, PUBLIC);
        wrong_rp.rp_id = "evil.example.com".into();
        let login = a.login_begin(PUBLIC, &outside(), T0).unwrap();
        assert_eq!(a.login_finish(&wrong_rp.get(&challenge_of(&login), 0), &outside(), T0), Err(Deny::Bad("the passkey answered for a different site")));
        let opts = a.register_begin(PUBLIC, TOKEN, "x", &outside(), T0).unwrap();
        let mut new_wrong = Device::new(9, PUBLIC);
        new_wrong.rp_id = "evil.example.com".into();
        assert_eq!(a.register_finish(&new_wrong.create(&challenge_of(&opts), 0), &outside(), T0).unwrap_err(), Deny::Bad("the passkey was made for a different site"));

        // A passkey made for the public address does not sign in on localhost, even with the same key.
        let on_local = Device::new(7, LOCAL);
        let login = a.login_begin(LOCAL, &outside(), T0).unwrap();
        assert_eq!(a.login_finish(&on_local.get(&challenge_of(&login), 0), &outside(), T0), Err(Deny::Bad("this passkey belongs to a different address")));
    }

    #[test]
    fn a_wrong_key_or_changed_reply_is_refused() {
        let (a, _) = gate();
        let phone = Device::new(7, PUBLIC);
        enroll(&a, &phone, 0);
        // Someone who knows the credential id but holds another key.
        let mut thief = Device::new(8, PUBLIC);
        thief.id = phone.id.clone();
        assert_eq!(sign_in(&a, &thief, 0, T0), Err(Deny::Bad("the signature is not valid")));
        // An unknown credential.
        assert_eq!(sign_in(&a, &Device::new(9, PUBLIC), 0, T0), Err(Deny::Bad("unknown passkey")));
        // Authenticator data changed after signing.
        let login = a.login_begin(PUBLIC, &outside(), T0).unwrap();
        let mut reply = phone.get(&challenge_of(&login), 0);
        reply.auth_data = B64.encode(auth_data(&phone.rp_id, FLAG_UP | FLAG_UV, 99, None));
        assert_eq!(a.login_finish(&reply, &outside(), T0), Err(Deny::Bad("the signature is not valid")));
    }

    #[test]
    fn the_device_must_verify_the_user() {
        let (a, _) = gate();
        let mut phone = Device::new(7, PUBLIC);
        enroll(&a, &phone, 0);
        phone.flags = FLAG_UP; // touched, but no PIN, face or fingerprint
        assert!(matches!(sign_in(&a, &phone, 0, T0), Err(Deny::Bad(m)) if m.starts_with("the device did not verify you")));
        let mut key = Device::new(8, PUBLIC);
        key.flags = FLAG_UP;
        let opts = a.register_begin(PUBLIC, TOKEN, "x", &outside(), T0).unwrap();
        assert!(a.register_finish(&key.create(&challenge_of(&opts), 0), &outside(), T0).is_err());
    }

    #[test]
    fn a_counter_that_goes_back_is_refused() {
        let (a, d) = gate();
        let key = Device::new(7, PUBLIC);
        enroll(&a, &key, 5);
        assert!(sign_in(&a, &key, 6, T0).is_ok());
        assert!(sign_in(&a, &key, 10, T0).is_ok());
        assert_eq!(list_passkeys(&d)[0].sign_count, 10);
        let copied = Err(Deny::Bad("this passkey's counter went backwards; it may have been copied"));
        assert_eq!(sign_in(&a, &key, 10, T0), copied, "standing still");
        assert_eq!(sign_in(&a, &key, 9, T0), copied, "going back");
        assert_eq!(sign_in(&a, &key, 0, T0), copied, "reset to zero");
        assert_eq!(list_passkeys(&d)[0].sign_count, 10, "a refused login does not move the counter");
        assert!(sign_in(&a, &key, 11, T0).is_ok());

        // Synced passkeys never count; zero twice is fine.
        let synced = Device::new(8, PUBLIC);
        enroll(&a, &synced, 0);
        assert!(sign_in(&a, &synced, 0, T0).is_ok());
        assert!(sign_in(&a, &synced, 0, T0).is_ok());
    }

    // ----- rate limit -----

    #[test]
    fn failed_attempts_are_limited_per_client() {
        let (a, _) = gate();
        for _ in 0..MAX_FAILS {
            assert_eq!(a.register_begin(PUBLIC, "guess", "x", &outside(), T0), Err(Deny::Bad("Wrong token")));
        }
        // Locked now, even with the right token, and for sign-in too.
        assert_eq!(a.register_begin(PUBLIC, TOKEN, "x", &outside(), T0 + 1), Err(Deny::Limited));
        assert_eq!(a.login_begin(PUBLIC, &outside(), T0 + 1).unwrap_err(), Deny::Limited);
        assert_eq!(a.login_finish(&Reply::default(), &outside(), T0 + 1), Err(Deny::Limited));
        // Someone else is not affected.
        let other = Client { local: false, key: "198.51.100.4".into() };
        assert!(a.register_begin(PUBLIC, TOKEN, "x", &other, T0 + 1).is_ok());
        // And the lock ends.
        assert_eq!(a.register_begin(PUBLIC, TOKEN, "x", &outside(), T0 + FAIL_WINDOW_SECS - 1), Err(Deny::Limited));
        assert!(a.register_begin(PUBLIC, TOKEN, "x", &outside(), T0 + FAIL_WINDOW_SECS).is_ok());
    }

    #[test]
    fn failed_sign_ins_count_too() {
        let (a, _) = gate();
        let phone = Device::new(7, PUBLIC);
        enroll(&a, &phone, 0);
        for _ in 0..MAX_FAILS {
            assert!(matches!(sign_in(&a, &Device::new(9, PUBLIC), 0, T0), Err(Deny::Bad(_))));
        }
        assert_eq!(a.login_begin(PUBLIC, &outside(), T0).unwrap_err(), Deny::Limited);
        let local = Client { local: true, key: "127.0.0.1".into() };
        for _ in 0..MAX_FAILS {
            assert_eq!(a.token_login("nope", &local, T0), Err(Deny::Bad("Wrong token")));
        }
        assert_eq!(a.token_login(TOKEN, &local, T0), Err(Deny::Limited));
    }

    #[test]
    fn the_failure_table_cannot_grow_without_bound() {
        let (a, _) = gate();
        for i in 0..(MAX_FAIL_KEYS + 10) {
            let c = Client { local: false, key: format!("10.0.{}.{}", i / 256, i % 256) };
            let _ = a.register_begin(PUBLIC, "guess", "x", &c, T0);
        }
        assert_eq!(a.lock(T0).fails.len(), MAX_FAIL_KEYS);
    }

    // ----- who is local -----

    fn headers(pairs: &[(&'static str, &str)]) -> HeaderMap {
        let mut h = HeaderMap::new();
        for (k, v) in pairs {
            h.append(*k, v.parse().unwrap());
        }
        h
    }
    fn loopback() -> Option<SocketAddr> {
        Some("127.0.0.1:50000".parse().unwrap())
    }

    #[test]
    fn local_means_this_computer_and_no_proxy() {
        assert!(Client::of(&headers(&[("host", "localhost:7777")]), loopback()).local);
        assert!(Client::of(&headers(&[("host", "127.0.0.1:7777")]), loopback()).local);
        assert!(Client::of(&headers(&[("host", "[::1]:7777")]), Some("[::1]:50000".parse().unwrap())).local);
        // Another machine on the network.
        assert!(!Client::of(&headers(&[("host", "localhost:7777")]), Some("192.168.1.20:50000".parse().unwrap())).local);
        // No socket address known: not local.
        assert!(!Client::of(&headers(&[("host", "localhost:7777")]), None).local);
        // cloudflared connects from 127.0.0.1 but carries the public host and Cloudflare's headers.
        let tunnel = Client::of(&headers(&[("host", "arqab.example.com"), ("cf-connecting-ip", "203.0.113.9"), ("x-forwarded-for", "203.0.113.9")]), loopback());
        assert_eq!(tunnel, Client { local: false, key: "203.0.113.9".into() });
        // Either sign alone is enough to be treated as outside.
        assert!(!Client::of(&headers(&[("host", "arqab.example.com")]), loopback()).local);
        assert!(!Client::of(&headers(&[("host", "localhost.evil.net:7777")]), loopback()).local);
        for h in ["cf-connecting-ip", "cf-ray", "cdn-loop", "x-forwarded-for", "x-forwarded-host", "x-forwarded-proto", "x-real-ip", "forwarded"] {
            assert!(!Client::of(&headers(&[("host", "localhost:7777"), (h, "x")]), loopback()).local, "{h}");
        }
        // Failures are counted per visitor, not per tunnel.
        assert_eq!(Client::of(&headers(&[("x-forwarded-for", "198.51.100.4, 10.0.0.1")]), loopback()).key, "198.51.100.4");
        assert_eq!(Client::of(&headers(&[("host", "localhost")]), loopback()).key, "127.0.0.1");
    }

    #[test]
    fn the_token_only_works_on_this_computer() {
        let (a, _) = gate();
        let local = Client { local: true, key: "127.0.0.1".into() };
        assert!(matches!(a.token_login(TOKEN, &outside(), T0), Err(Deny::Bad(m)) if m.starts_with("The token only signs in")));
        let session = a.token_login(TOKEN, &local, T0).unwrap();
        assert!(a.session_ok(&session, T0));
        assert!(a.bearer_ok(TOKEN, &local));
        assert!(!a.bearer_ok(TOKEN, &outside()));
        assert!(!a.bearer_ok("wrong", &local));

        // The same through HTTP headers, as the API middleware sees it.
        let bearer = format!("Bearer {TOKEN}");
        assert!(a.allows(&headers(&[("host", "localhost:7777"), ("authorization", &bearer)]), loopback()));
        assert!(!a.allows(&headers(&[("host", "arqab.example.com"), ("cf-connecting-ip", "203.0.113.9"), ("authorization", &bearer)]), loopback()));
        assert!(!a.allows(&headers(&[("host", "localhost:7777")]), loopback()));
        // The old cookie that carried the token itself is no longer accepted anywhere.
        assert!(!a.allows(&headers(&[("host", "localhost:7777"), ("cookie", &format!("arqab_token={TOKEN}"))]), loopback()));
        // A session cookie works from anywhere.
        let cookie = format!("theme=dark; {SESSION_COOKIE}={session}");
        assert!(a.allows(&headers(&[("host", "arqab.example.com"), ("cf-connecting-ip", "203.0.113.9"), ("cookie", &cookie)]), loopback()));
    }

    // ----- sessions -----

    #[test]
    fn sessions_end_and_can_be_revoked() {
        let (a, d) = gate();
        let phone = Device::new(7, PUBLIC);
        let laptop = Device::new(8, PUBLIC);
        enroll(&a, &phone, 0);
        enroll(&a, &laptop, 0);
        let s1 = sign_in(&a, &phone, 0, T0).unwrap();
        let s2 = sign_in(&a, &laptop, 0, T0).unwrap();
        assert_ne!(s1, s2);

        // Expiry.
        assert!(a.session_ok(&s1, T0 + SESSION_SECS - 1));
        assert!(!a.session_ok(&s1, T0 + SESSION_SECS));

        // The file holds a hash, not the cookie value.
        let on_disk = std::fs::read_to_string(sessions_path(&d)).unwrap();
        assert!(!on_disk.contains(&s1) && on_disk.contains(&hex(&sha256(s1.as_bytes()))));

        // `arqab passkeys remove` from another process: that passkey and its session stop, the other stays.
        assert!(remove_passkey(&d, "nobody").unwrap().is_empty());
        assert_eq!(remove_passkey(&d, &B64.encode(&phone.id)[..8]).unwrap().len(), 1);
        assert!(!a.session_ok(&s1, T0 + 2));
        assert!(a.session_ok(&s2, T0 + 2));
        assert_eq!(sign_in(&a, &phone, 0, T0 + 2), Err(Deny::Bad("unknown passkey")));

        // Logout ends one session.
        let s3 = sign_in(&a, &laptop, 0, T0 + 2).unwrap();
        a.logout(&s3, T0 + 2);
        assert!(!a.session_ok(&s3, T0 + 2));
        assert!(a.session_ok(&s2, T0 + 2));

        // `arqab new-token` from another process: everyone is signed out, passkeys stay.
        revoke_sessions(&d).unwrap();
        revoke_sessions(&d).unwrap();
        assert!(!a.session_ok(&s2, T0 + 3));
        assert!(sign_in(&a, &laptop, 0, T0 + 3).is_ok());
    }

    // ----- HTTP -----

    fn request(uri: &str, pairs: &[(&'static str, &str)], peer: Option<SocketAddr>) -> Request {
        let mut req = Request::builder().uri(uri).body(Body::empty()).unwrap();
        *req.headers_mut() = headers(pairs);
        if let Some(p) = peer {
            req.extensions_mut().insert(ConnectInfo(p));
        }
        req
    }

    #[test]
    fn the_session_cookie_is_locked_down() {
        let c = session_cookie("abc");
        let parts: Vec<&str> = c.split("; ").collect();
        assert_eq!(parts[0], "arqab_session=abc");
        for flag in ["HttpOnly", "Secure", "SameSite=Strict", "Path=/"] {
            assert!(parts.contains(&flag), "{flag} missing in {c}");
        }
        assert!(parts.contains(&format!("Max-Age={}", 30 * 24 * 3600).as_str()), "expires after 30 days");
        assert!(!c.contains("Domain="), "never shared with other hostnames");
        assert!(clear_cookie().contains("Max-Age=0"));
        assert_eq!(cookie(&headers(&[("cookie", "a=1; arqab_session=xyz; b=2")]), SESSION_COOKIE), Some("xyz"));
        assert_eq!(cookie(&headers(&[("cookie", "arqab_session_old=1")]), SESSION_COOKIE), None);
    }

    #[tokio::test]
    async fn the_recovery_link_sets_the_cookie_only_on_this_computer() {
        let (a, _) = gate();
        let a = Arc::new(a);
        let uri = format!("/login?token={TOKEN}");

        let res = login_page(State(a.clone()), request(&uri, &[("host", "localhost:7777")], loopback())).await;
        assert_eq!(res.status(), StatusCode::SEE_OTHER);
        let set = res.headers().get(header::SET_COOKIE).unwrap().to_str().unwrap().to_owned();
        assert!(set.starts_with("arqab_session=") && set.contains("; HttpOnly") && set.contains("; Secure") && set.contains("; SameSite=Strict"));
        assert!(!set.contains(TOKEN), "the cookie never carries the token");
        let id = set.split(';').next().unwrap().trim_start_matches("arqab_session=");
        assert!(a.session_ok(id, now()));

        // The same link opened through the tunnel does nothing.
        let via_tunnel = [("host", "arqab.example.com"), ("cf-connecting-ip", "203.0.113.9")];
        let res = login_page(State(a.clone()), request(&uri, &via_tunnel, loopback())).await;
        assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
        assert!(res.headers().get(header::SET_COOKIE).is_none());

        // Without a token it is just the page.
        let res = login_page(State(a.clone()), request("/login", &via_tunnel, loopback())).await;
        assert_eq!(res.status(), StatusCode::OK);
        assert!(res.headers().get("content-security-policy").is_some());
    }

    #[tokio::test]
    async fn a_passkey_login_over_http_sets_the_cookie() {
        let (a, _) = gate();
        let a = Arc::new(a);
        let phone = Device::new(7, PUBLIC);
        enroll(&a, &phone, 0);
        let post = |path: &str, origin: &str, body: Value| {
            let mut req = request(path, &[("host", "arqab.example.com"), ("cf-connecting-ip", "203.0.113.9"), ("origin", origin)], loopback());
            *req.body_mut() = Body::from(body.to_string());
            req
        };
        async fn body(res: Response) -> Value {
            serde_json::from_slice(&axum::body::to_bytes(res.into_body(), 1 << 20).await.unwrap()).unwrap()
        }

        // Another site's page cannot start a sign-in.
        let res = login_begin(State(a.clone()), post("/auth/login/begin", "https://evil.example.com", json!({}))).await;
        assert_eq!(res.status(), StatusCode::FORBIDDEN);

        let res = login_begin(State(a.clone()), post("/auth/login/begin", PUBLIC, json!({}))).await;
        assert_eq!(res.status(), StatusCode::OK);
        let reply = phone.get(&challenge_of(&body(res).await), 0);
        let reply = json!({"id": reply.id, "clientDataJSON": reply.client_data, "authenticatorData": reply.auth_data, "signature": reply.signature});
        let res = login_finish(State(a.clone()), post("/auth/login/finish", PUBLIC, reply.clone())).await;
        assert_eq!(res.status(), StatusCode::OK);
        let set = res.headers().get(header::SET_COOKIE).unwrap().to_str().unwrap().to_owned();
        for flag in ["HttpOnly", "Secure", "SameSite=Strict", "Path=/", "Max-Age=2592000"] {
            assert!(set.split("; ").any(|p| p == flag), "{flag} missing in {set}");
        }
        let id = set.split(';').next().unwrap().trim_start_matches("arqab_session=").to_owned();
        assert!(a.session_ok(&id, now()));

        // Replaying the captured request gives no cookie.
        let res = login_finish(State(a.clone()), post("/auth/login/finish", PUBLIC, reply)).await;
        assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
        assert!(res.headers().get(header::SET_COOKIE).is_none());

        // Signing out clears it.
        let mut req = post("/auth/logout", PUBLIC, json!({}));
        req.headers_mut().insert(header::COOKIE, format!("arqab_session={id}").parse().unwrap());
        let res = logout(State(a.clone()), req).await;
        assert!(res.headers().get(header::SET_COOKIE).unwrap().to_str().unwrap().contains("Max-Age=0"));
        assert!(!a.session_ok(&id, now()));

        // A body that is too large is refused before it is parsed.
        let res = login_finish(State(a.clone()), post("/auth/login/finish", PUBLIC, json!({"clientDataJSON": "x".repeat(MAX_BODY)}))).await;
        assert_eq!(res.status(), StatusCode::PAYLOAD_TOO_LARGE);
    }

    /// The whole app on a real socket: the router from web.rs, real HTTP, a real peer address.
    #[tokio::test]
    async fn the_running_app_is_closed_until_you_sign_in() {
        let d = dir();
        std::env::set_var("ARQAB_HOME", &d); // web::router keeps passkeys and sessions here
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let cfg = crate::config::Config { token: TOKEN.into(), port, public_origin: Some(PUBLIC.into()), library_dir: d.join("lib"), open_to_network: true, ..Default::default() };
        let db = d.join("t.sqlite");
        let app = Arc::new(crate::web::App::new(cfg, crate::db::open(&db).unwrap(), db));
        tokio::spawn(async move {
            axum::serve(listener, crate::web::router(app).into_make_service_with_connect_info::<SocketAddr>()).await.unwrap();
        });

        // Sends one request and returns (status, head, body).
        let http = move |method: &str, path: &str, extra: &[(&str, &str)], body: &str| {
            let mut req = format!("{method} {path} HTTP/1.1\r\nConnection: close\r\nContent-Length: {}\r\n", body.len());
            if !extra.iter().any(|(k, _)| k.eq_ignore_ascii_case("host")) {
                req += &format!("Host: localhost:{port}\r\n");
            }
            for (k, v) in extra {
                req += &format!("{k}: {v}\r\n");
            }
            req += "\r\n";
            req += body;
            async move {
                let text = tokio::task::spawn_blocking(move || {
                    use std::io::{Read, Write};
                    let mut s = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
                    s.write_all(req.as_bytes()).unwrap();
                    let mut out = String::new();
                    s.read_to_string(&mut out).unwrap();
                    out
                })
                .await
                .unwrap();
                let (head, body) = text.split_once("\r\n\r\n").unwrap_or((&text, ""));
                let status: u16 = head.split(' ').nth(1).unwrap().parse().unwrap();
                (status, head.to_owned(), body.to_owned())
            }
        };
        let session_in = |head: &str| head.lines().find_map(|l| l.strip_prefix("set-cookie: ")).map(|c| c.split(';').next().unwrap().to_owned());
        let tunnel = [("Host", "arqab.example.com"), ("CF-Connecting-IP", "203.0.113.9"), ("X-Forwarded-For", "203.0.113.9")];
        let bearer = format!("Bearer {TOKEN}");
        let local = format!("http://localhost:{port}");

        // Closed without a session.
        let (status, head, _) = http("GET", "/", &[], "").await;
        assert!(status == 303 && head.contains("location: /login"), "{head}");
        let (status, _, body) = http("GET", "/api/summary", &[], "").await;
        assert!(status == 401 && body.contains("sign in required"), "{status} {body}");
        assert_eq!(http("GET", "/api/summary", &[("Cookie", &format!("arqab_token={TOKEN}"))], "").await.0, 401);
        assert_eq!(http("GET", "/api/summary", &[("Cookie", "arqab_session=guess")], "").await.0, 401);
        // The sign-in page and its script are open.
        let (status, _, body) = http("GET", "/login", &tunnel, "").await;
        assert!(status == 200 && body.contains("Sign in with a passkey"));
        assert_eq!(http("GET", "/login.js", &tunnel, "").await.0, 200);

        // The token works on this computer and nowhere else.
        assert_eq!(http("GET", "/api/summary", &[("Authorization", &bearer)], "").await.0, 200);
        assert_eq!(http("GET", "/api/summary", &[tunnel[0], tunnel[1], ("Authorization", &bearer)], "").await.0, 401);
        assert_eq!(http("GET", &format!("/login?token={TOKEN}"), &tunnel, "").await.0, 401);
        let (status, head, _) = http("GET", &format!("/login?token={TOKEN}"), &[], "").await;
        assert_eq!(status, 303);
        let cookie = session_in(&head).unwrap();
        assert!(head.contains("; Path=/; HttpOnly; Secure; SameSite=Strict; Max-Age=2592000"), "{head}");
        assert_eq!(http("GET", "/", &[("Cookie", &cookie)], "").await.0, 200);

        // A passkey: made with the token, then used to sign in through the "tunnel".
        let phone = Device::new(7, PUBLIC);
        let json = ("Content-Type", "application/json");
        let origin = ("Origin", PUBLIC);
        let post = [tunnel[0], tunnel[1], json, origin];
        assert_eq!(http("POST", "/auth/register/begin", &post, r#"{"token":"wrong"}"#).await.0, 401);
        assert_eq!(http("POST", "/auth/login/begin", &[tunnel[0], tunnel[1], json, ("Origin", "https://evil.example.com")], "{}").await.0, 403);
        let (status, _, body) = http("POST", "/auth/register/begin", &post, &json!({"token": TOKEN, "name": "Phone"}).to_string()).await;
        assert_eq!(status, 200, "{body}");
        let made = phone.create(&challenge_of(&serde_json::from_str(&body).unwrap()), 0);
        let made = json!({"id": made.id, "clientDataJSON": made.client_data, "attestationObject": made.attestation}).to_string();
        assert_eq!(http("POST", "/auth/register/finish", &post, &made).await.0, 200);
        assert_eq!(http("POST", "/auth/register/finish", &post, &made).await.0, 401, "replayed registration");

        let (status, _, body) = http("POST", "/auth/login/begin", &post, "{}").await;
        assert_eq!(status, 200);
        let reply = phone.get(&challenge_of(&serde_json::from_str(&body).unwrap()), 0);
        let reply = json!({"id": reply.id, "clientDataJSON": reply.client_data, "authenticatorData": reply.auth_data, "signature": reply.signature}).to_string();
        let (status, head, _) = http("POST", "/auth/login/finish", &post, &reply).await;
        assert_eq!(status, 200);
        let cookie = session_in(&head).unwrap();
        assert!(head.contains("; Path=/; HttpOnly; Secure; SameSite=Strict; Max-Age=2592000"), "{head}");
        assert_eq!(http("POST", "/auth/login/finish", &post, &reply).await.0, 401, "replayed sign-in");
        assert_eq!(http("GET", "/api/summary", &[tunnel[0], tunnel[1], ("Cookie", &cookie)], "").await.0, 200);

        // On localhost the sign-in offers the localhost site id.
        let (_, _, body) = http("POST", "/auth/login/begin", &[json, ("Origin", &local)], "{}").await;
        assert!(body.contains(r#""rpId":"localhost""#), "{body}");

        // `arqab passkeys remove` and `arqab new-token` take effect while it runs.
        assert_eq!(remove_passkey(&d, "phone").unwrap().len(), 1);
        tokio::time::sleep(std::time::Duration::from_millis(1100)).await;
        assert_eq!(http("GET", "/api/summary", &[tunnel[0], tunnel[1], ("Cookie", &cookie)], "").await.0, 401);
    }

    #[test]
    fn only_real_addresses_become_sites() {
        let s = site("https://Arqab.Example.com/").unwrap();
        assert_eq!((s.origin.as_str(), s.rp_id.as_str()), ("https://arqab.example.com", "arqab.example.com"));
        assert_eq!(site("https://arqab.example.com:8443").unwrap().rp_id, "arqab.example.com");
        assert_eq!(site("http://localhost:7777").unwrap().rp_id, "localhost");
        assert!(site("http://arqab.example.com").is_none(), "plain http outside localhost has no passkeys");
        assert!(site("arqab.example.com").is_none());
        assert!(site("https://").is_none());
        assert!(site("https://a b.com").is_none());
        // A bad public_origin is ignored; localhost still works.
        let a = Auth::open(TOKEN, Some("ftp://x"), 7777, &dir());
        assert!(a.login_begin(LOCAL, &outside(), T0).is_ok());
        assert_eq!(a.login_begin("ftp://x", &outside(), T0).unwrap_err(), Deny::Origin);
    }

    #[test]
    fn token_compare() {
        assert!(same("abc", "abc"));
        assert!(!same("abc", "abd"));
        assert!(!same("abc", "abcd"));
        assert!(!same("", "abc"));
    }
}
