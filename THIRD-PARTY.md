# Parts made by others

Everything here may be passed on. Each part keeps its own licence.

## In this repository

| Part | Where | Made by | Licence |
|---|---|---|---|
| Commissioner, the typeface | `ui/fonts`, `docs/fonts`, and as lettering in the pictures | The Commissioner Project Authors, [source](https://github.com/kosbarts/Commissioner) | SIL Open Font License 1.1, [full text](ui/fonts/commissioner-OFL.txt). It may be passed on with its licence, and not sold on its own |
| three.js, release 188 | `ui/vendor`, and a part of it in `docs/lib/three.js` | three.js authors, [source](https://github.com/mrdoob/three.js) | MIT, [full text](ui/vendor/THREE-LICENSE) |
| Body, face, suit, hair and eyes of the seated person, as pictures only | `ui/assets/figure` | MakeHuman and MPFB: Data Collection AB, Joel Palmius, Jonas Hauquier | CC0 1.0. The models themselves are not in here |

Made for Arqab, and under this repository's MIT licence: the brain and its surface (`ui/assets/mind`), the cells, the icon, the pictures of the app and the words. The brain is an original model, not a scan of a person.

## Fetched when you build

Cargo downloads these; they are not in this repository. `Cargo.lock` names every one of them with its version. All 171 allow use and passing on:

- **MIT, Apache 2.0, or a choice that includes one of them**: all but the ones below. Among them: tokio, axum, hyper, tower, clap, serde, rusqlite, rust-embed, rand, sha2, p256, rsa, base64, toml, dirs.
- **BSD 3-Clause**: subtle, and part of matchit.
- **Zlib**: foldhash.
- **MPL 2.0**: option-ext. It is used unchanged; changes to its own files would have to be shared.
- **Unicode 3.0**, for the tables in unicode-ident.
- SQLite, which comes inside libsqlite3-sys, is in the public domain.

If you pass on a finished program, send the licence texts of these parts with it. `cargo about` or `cargo deny` can list them.

## Used, not included

Claude Code, Codex and T3 Code are programs of their own, with their own terms. Their names belong to their owners.
