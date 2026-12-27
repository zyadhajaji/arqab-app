# Security

Arqab reads every chat you had with your agents, and can start agents that change files. This page says what guards that, what does not, and what will be fixed first.

**Report a problem** through "Report a vulnerability" on the repository's Security tab. Please do not open a public issue for it.

## Who could do harm

| Who | What protects you today (and the test) | What is missing | How bad |
|---|---|---|---|
| **Another website** you visit calls `localhost:7777` | Every `/api` call needs a session. The cookie is `SameSite=Strict` (`the_session_cookie_is_locked_down`), and changes are only taken from Arqab's own page (`changes_come_from_our_own_page`). Arqab cannot be framed. | There is no list of allowed host names. A site that points its own name at 127.0.0.1 gets the app's files without a session, but no data. | Low |
| **Other programs** on your computer | Arqab listens on 127.0.0.1 only, and refuses another address without `--open-to-network` (`an_open_address_needs_its_own_yes`). Hook answers are signed with the token (`hook_output_is_limited_to_its_one_answer`). | A program running as you can read the token in `config.toml`, and the chats themselves. On Windows the file is as private as its folder: private in your home folder and after `-DataDir`, perhaps open to other accounts in a folder you chose yourself. | High if you run such a program, and Arqab cannot stop it. Low otherwise |
| **Text that gives orders**: a chat, note, web page or file | What was looked up can never start anything; only your own sentence can (`a_note_can_never_cause_an_act`). A proposal is checked field by field (`a_proposal_is_checked_field_by_field`), needs your yes, and that yes works once, for five minutes (`a_yes_works_once_and_not_for_long`). | An answer can still be misled. A scout that can read files and also search the web can be talked into putting what it read into a search. | Medium |
| **Agents that run code** | Agents get a fixed list of tools (`the_flags_never_open_the_gates`) and no keys from your environment (`children_get_only_what_they_need`). Builders work in their own branch and copy (`a_builder_works_on_its_own_branch`). | "Let it run the project's tests" runs any code in that copy with all your rights. There is no sandbox. It is off until you tick it. | High when ticked |
| **Someone signing in from outside** | Passkeys that check your face, finger or PIN (`the_device_must_verify_the_user`), and a limit on wrong tries (`failed_attempts_are_limited_per_client`). The token signs in only on the computer itself (`the_token_only_works_on_this_computer`). | Your key can add a device, and that device can then sign in from anywhere, for as long as its passkey exists. So a passkey can only be added on the computer itself (`a_passkey_from_another_device_needs_the_flag`). Only while you run Arqab with `--open-to-network` can another device be added: then anyone who has seen your key, for example in a photo of your screen, could add theirs. Use the flag for a few minutes, then start Arqab without it. `arqab passkeys` shows every device and removes one; `arqab new-token` makes the old key useless but keeps the passkeys. | High while the flag is on and your key has leaked. Low otherwise |

## What will be fixed, in this order

1. **Add a phone with a code that works once** and for ten minutes, made on the computer. The token then never leaves it.
2. **Scouts read or search, not both**, unless you allow it for that mission.
3. **Answer only to known host names**: localhost, 127.0.0.1 and your own address.
4. **Limit `config.toml` to your account on Windows** wherever it is, as on macOS and Linux.
5. **Run tests in a sandbox** where the system has one. Until then the tick box says what it allows.

## What Arqab does not do

- It has no API keys and asks for none. Agents and answers use the programs you are signed in to.
- It sends nothing anywhere by itself. When you talk to an engine, your question and the notes that match it go to that engine. When you speak instead of type, some browsers send the sound to their maker to turn it into text.
- It covers keys and passwords it recognises in old chats (`secrets_are_masked_and_ordinary_text_is_not`). It cannot recognise all of them.

`arqab demo` runs without a sign-in, because everything in it is invented. It answers only on localhost and refuses other host names (`the_demo_touches_nothing_of_the_owners`).
