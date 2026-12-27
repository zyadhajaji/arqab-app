# Opening Arqab from outside

Arqab keeps running on your Windows PC and all data stays there. A Cloudflare
Tunnel gives it a public https address on your own domain, and passkeys (Face
ID, fingerprint, Windows Hello) are the login.

```
phone ── https://arqab.example.com ──> Cloudflare ──(tunnel, outbound only)──> cloudflared on the PC ──> http://127.0.0.1:7777
```

No port is opened on your router. `cloudflared` dials out to Cloudflare; Arqab
keeps listening on `127.0.0.1` only. The PC has to be on and awake.

Examples below use `arqab.example.com`; put your own domain there. Nothing in this document has been
done for you: every account, DNS and install step is yours to run.

## 1. Which way to put it on your domain

This page takes a domain whose DNS is at Vercel, with a website on it, as the
starting point. Other hosts work the same way. A passkey is tied to the exact hostname
in the browser's address bar (its "RP ID"), so that hostname must be settled
before you create passkeys. Changing it later means creating them again.

| | (a) CNAME at Vercel DNS to `<tunnel-id>.cfargotunnel.com` | (b) Move the domain's DNS to Cloudflare | (c) Vercel project that rewrites to the tunnel |
|---|---|---|---|
| Works on the free plans | **No** | Yes | Only with a second domain on Cloudflare |
| Why | Cloudflare only routes `cfargotunnel.com` for hostnames in a zone on the same Cloudflare account. Keeping DNS elsewhere needs a "partial (CNAME) setup", which is Business or Enterprise; a zone for just the subdomain is Enterprise only. | The "full setup" is on the Free plan. | A named tunnel still needs a hostname in a Cloudflare zone; quick tunnels (`trycloudflare.com`) change address on every start. |
| Your website | unchanged | Stays on Vercel. You copy Vercel's records into Cloudflare DNS as "DNS only". | unchanged |
| Hostname the browser sees (passkey RP ID) | n/a | `arqab.example.com` | `arqab.example.com` (Vercel answers, then fetches from the tunnel) |
| Hops | n/a | browser, Cloudflare, PC | browser, Vercel, Cloudflare, PC |
| Catches | n/a | One nameserver change for the whole domain; mail and other records must be copied first. | The tunnel's own hostname is a second public door that also has to be locked. Vercel cuts requests off at 120 s, counts them as usage, and new projects cache proxied responses unless told not to. Cloudflare Access cannot sit in front, because Vercel is the visitor. |
| Cloudflare Access as a second lock | n/a | Yes | No |

Sources: Cloudflare "DNS records" for Tunnel, "Partial (CNAME) setup",
"Subdomain setup", "Full setup", the Tunnel FAQ and "Quick Tunnels"; Vercel
"Rewrites", "Limits", "Managing nameservers" and "Cloudflare with Vercel".

**Recommendation: (b).** It is the only free option that works without a
second domain, it has the fewest moving parts, and it is the only one where
Cloudflare Access can be added. Your site keeps being served by Vercel; only
the nameservers change.

Passkeys work the same in (b) and (c), because the browser sees
`arqab.example.com` in both. In (c) Arqab would still tell outside
requests from local ones (Vercel adds `x-forwarded-for`), but it is more to
run for no gain.

## 2. Move the DNS to Cloudflare (once)

1. Create a free Cloudflare account and add `example.com` (Free plan).
2. Cloudflare scans your current records. Compare the list with Vercel
   (Domains, then the domain) before going on, and add anything missing:
   - the site's records, exactly as Vercel shows them under Project, Settings,
     Domains (an A record for the apex and a project-specific CNAME for
     `www`). Set them to **DNS only** (grey cloud). Vercel recommends this.
   - mail records (MX, SPF/DKIM/DMARC TXT) and any verification TXT records.
3. If DNSSEC is on at the registrar, turn it off first.
4. Change the nameservers to the two Cloudflare gives you. If the domain was
   bought through Vercel: Domains, the domain, Nameservers, Edit. "Restore
   Original Nameservers" undoes it.
5. Wait until Cloudflare shows the domain as Active (minutes to a day). Check
   that your website and mail still work.

## 3. Install cloudflared

Download the Windows 64-bit MSI from Cloudflare's own release page
(`github.com/cloudflare/cloudflared/releases`, linked from Cloudflare's
"Downloads" doc). `winget install --id Cloudflare.cloudflared` fetches the
same file, but Cloudflare's docs do not mention it.

Check it before running it. Smart App Control only lets signed, known programs
run, so look at the signature yourself:

```powershell
$exe = (Get-Command cloudflared).Source
Get-AuthenticodeSignature $exe | Format-List Status, StatusMessage, @{n='Signer';e={$_.SignerCertificate.Subject}}
Get-FileHash $exe -Algorithm SHA256      # compare with the checksum on the release page
```

`Status` must be `Valid` and the signer must be `CN="Cloudflare, Inc."`. If the status is anything else, or
Smart App Control blocks it, stop: do not turn Smart App Control off (it cannot
be turned back on without resetting Windows). Cloudflare's docs do not promise
that the Windows build is signed, so this check is the evidence.
`scripts/tunnel.ps1` runs the same check and refuses to go on when it fails.

cloudflared on Windows does not update itself; install a new MSI now and then.

## 4. Create the tunnel and the service

```powershell
.\scripts\tunnel.ps1 -Hostname arqab.example.com            # prints what it would do; changes nothing
.\scripts\tunnel.ps1 -Hostname arqab.example.com -Apply     # from PowerShell "Run as administrator"
```

With `-Apply` the script:

1. checks the cloudflared signature;
2. runs `cloudflared tunnel login` (your browser opens; pick the domain);
3. creates a named tunnel `arqab` if there is none;
4. runs `cloudflared tunnel route dns arqab arqab.example.com`, which adds
   the proxied CNAME to `<tunnel-id>.cfargotunnel.com` in your Cloudflare zone;
5. writes `config.yml` and copies the tunnel credentials to
   `C:\Windows\System32\config\systemprofile\.cloudflared` (readable by
   administrators only), validates it;
6. installs the `Cloudflared` Windows service, points it at that config and
   starts it. It starts with Windows from then on.

The config it writes:

```yaml
tunnel: <tunnel-id>
credentials-file: C:\Windows\System32\config\systemprofile\.cloudflared\<tunnel-id>.json
ingress:
  - hostname: arqab.example.com
    service: http://127.0.0.1:7777
  - service: http_status:404
```

Leave `httpHostHeader` unset. Remove everything again with
`.\scripts\tunnel.ps1 -Hostname arqab.example.com -Remove -Apply`.

## 5. Tell Arqab its address, then create passkeys

1. In `config.toml` (`arqab info` shows where) add, above the first `[section]` if any:

   ```toml
   public_origin = "https://arqab.example.com"
   ```

   Restart Arqab. Keep `bind = "127.0.0.1"`.
2. On the PC run `arqab info --show-key` when nobody is watching. It prints two
   links that hold your key.
3. Arqab adds a passkey only on the PC itself. To add other devices, stop Arqab,
   start it with `arqab serve --open-to-network`, do steps 4 and 5, then stop it and
   start it as always. With `bind` as above, this does not open it to your network:
   it only lets a device that comes through the tunnel add a passkey.
4. **Phone:** get the "New device" link onto the phone privately (type it, or
   a note only you can read). It opens the sign-in page with the token filled
   in; tap "Create a passkey", confirm with Face ID or fingerprint. The token
   sits after `#`, so it is never sent to Cloudflare or written to a log.
5. **PC:** open the same link in the PC's browser and create a passkey with
   Windows Hello. For `http://localhost:7777` either use the "On this PC"
   link (token) or create a second passkey there: a passkey for
   `arqab.example.com` does not work on `localhost`, by design.
6. `arqab passkeys` lists them; `arqab passkeys remove <name>` removes one and
   signs that device out. `arqab new-token` makes a new token and signs every
   device out; passkeys keep working.

### What protects it

- From outside, only a passkey signs in. The device must verify you (face,
  fingerprint or PIN) every time.
- The token alone signs in only on the PC itself. Arqab treats a request as
  local only when it comes from the loopback address, is addressed to
  `localhost`, and carries none of the headers Cloudflare and Vercel always
  add. Through the tunnel the token can do nothing, except while Arqab runs with
  `--open-to-network`: then it can add a passkey. So keep it private.
- Sessions last 30 days and live in a cookie scripts cannot read (`HttpOnly`,
  `Secure`, `SameSite=Strict`).
- Five failed attempts from one visitor lock that visitor out for five minutes.
- Passkeys are in `passkeys.json` and sessions (hashed) in `sessions.json`
  next to `config.toml`. Deleting the index database does not touch them.

### What changes for existing setups

- The old `/login?token=` link and `Authorization: Bearer <token>` now work
  only on the PC. A phone that used the link over Tailscale or the LAN is
  signed out. Plain `http://` addresses other than `localhost` cannot use
  passkeys (browsers require https), so use the public address there.
- The browser on the PC signs in once more (token link or passkey).

## 6. Optional second lock: Cloudflare Access

Access asks "who are you?" at Cloudflare, before a request reaches your PC.
The Zero Trust Free plan covers 50 users.

1. Zero Trust dashboard, Access, Applications, add a **Self-hosted**
   application for `arqab.example.com`.
2. Policy: Allow, Include, Emails, your address. Login method: One-time PIN
   (Cloudflare emails a code; no other identity provider needed).
3. Pick a long session (for example a month) so the email step is rare.

Passkeys are unaffected: the hostname stays the same, Access only adds its own
`CF_Authorization` cookie. Two things to know:

- Installing Arqab to the home screen may stop working, because browsers fetch
  the web manifest without cookies and Access answers with its login page. If
  that matters, add a second Access application for the path
  `/manifest.webmanifest` with a Bypass policy. It holds nothing private.
- If email is ever unavailable you cannot get past Access from outside. The PC
  itself (`http://localhost:7777`) always works.

## Checks

| Check | How |
|---|---|
| Service is running | `Get-Service cloudflared` |
| Tunnel is connected | `cloudflared tunnel info arqab` |
| Public address answers | open `https://arqab.example.com/login` on mobile data |
| The token link is closed from outside | open `https://arqab.example.com/login?token=x` (a made-up value, never the real token): it must answer "The token only signs in on the computer Arqab runs on" |
| API is closed | `https://arqab.example.com/api/summary` in a private window answers `sign in required` |
