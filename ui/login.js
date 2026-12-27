// The sign-in page: passkey login, and creating a passkey with the token.
"use strict";

const msg = document.getElementById("msg");
const signin = document.getElementById("signin");
const setup = document.getElementById("setup");
const form = document.getElementById("register");

function say(text, bad) {
  msg.textContent = text;
  msg.classList.toggle("bad", !!bad);
}

const enc = (buf) => {
  let s = "";
  for (const b of new Uint8Array(buf)) s += String.fromCharCode(b);
  return btoa(s).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
};
const dec = (text) => {
  const s = atob(text.replace(/-/g, "+").replace(/_/g, "/"));
  return Uint8Array.from(s, (c) => c.charCodeAt(0));
};

async function post(path, body) {
  const res = await fetch(path, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    credentials: "same-origin",
    body: JSON.stringify(body || {}),
  });
  const data = await res.json().catch(() => ({}));
  if (!res.ok) throw new Error(data.error || `Request failed (${res.status})`);
  return data;
}

// What the browser reports when the person cancels or the device has nothing to offer.
function explain(e, creating) {
  if (e && e.name === "NotAllowedError") return creating ? "Cancelled. Nothing was created." : "Cancelled, or this device has no passkey for Arqab yet. Set it up below.";
  if (e && e.name === "InvalidStateError") return "This device already has a passkey for Arqab. Use Sign in.";
  if (e && e.name === "SecurityError") return "Passkeys do not work at this address. Open Arqab at its https address, or at http://localhost on the computer it runs on.";
  return (e && e.message) || "Something went wrong.";
}

async function signIn() {
  signin.disabled = true;
  say("Waiting for your device…");
  try {
    const opts = await post("/auth/login/begin");
    const cred = await navigator.credentials.get({
      publicKey: {
        challenge: dec(opts.challenge),
        rpId: opts.rpId,
        timeout: opts.timeout,
        userVerification: opts.userVerification,
        allowCredentials: [],
      },
    });
    await post("/auth/login/finish", {
      id: enc(cred.rawId),
      clientDataJSON: enc(cred.response.clientDataJSON),
      authenticatorData: enc(cred.response.authenticatorData),
      signature: enc(cred.response.signature),
    });
    location.replace("/");
  } catch (e) {
    say(explain(e, false), true);
    signin.disabled = false;
  }
}

async function register(e) {
  e.preventDefault();
  const button = form.querySelector("button");
  const data = new FormData(form);
  button.disabled = true;
  say("Waiting for your device…");
  try {
    const opts = await post("/auth/register/begin", { token: String(data.get("token")).trim(), name: String(data.get("name") || guessName()) });
    const cred = await navigator.credentials.create({
      publicKey: {
        ...opts,
        challenge: dec(opts.challenge),
        user: { ...opts.user, id: dec(opts.user.id) },
        excludeCredentials: opts.excludeCredentials.map((c) => ({ ...c, id: dec(c.id) })),
      },
    });
    await post("/auth/register/finish", {
      id: enc(cred.rawId),
      clientDataJSON: enc(cred.response.clientDataJSON),
      attestationObject: enc(cred.response.attestationObject),
    });
    form.reset();
    setup.open = false;
    say("Passkey created. Signing in…");
    await signIn();
  } catch (err) {
    say(explain(err, true), true);
  } finally {
    button.disabled = false;
  }
}

function guessName() {
  const ua = navigator.userAgent;
  for (const [test, name] of [[/iPhone/, "iPhone"], [/iPad/, "iPad"], [/Android/, "Android"], [/Windows/, "Windows PC"], [/Mac/, "Mac"], [/Linux/, "Linux"]]) {
    if (test.test(ua)) return name;
  }
  return "Passkey";
}

// A setup link looks like /login#token=... ; the part after # never leaves the browser.
const fromLink = new URLSearchParams(location.hash.slice(1)).get("token");
if (fromLink) {
  form.elements.token.value = fromLink;
  form.elements.name.value = guessName();
  setup.open = true;
  history.replaceState(null, "", location.pathname);
}

// The token alone only signs in on the computer Arqab runs on.
if (["localhost", "127.0.0.1", "[::1]"].includes(location.hostname)) {
  document.getElementById("recover").hidden = false;
}

if (!window.PublicKeyCredential) {
  signin.disabled = true;
  form.querySelector("button").disabled = true;
  say(window.isSecureContext ? "This browser does not support passkeys." : "Passkeys need https, or http://localhost on the computer Arqab runs on.", true);
} else {
  signin.addEventListener("click", signIn);
  form.addEventListener("submit", register);
}
