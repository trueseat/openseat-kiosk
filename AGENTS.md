# Rules for agents in this repository

EGM artifact directory: docs/designs

1.  Keep it minimal. A new feature needs a reason.
2.  Only the owner decides. Word everything else as a proposal, an assumption
    or an open question.
3.  Write no personal names, e-mail addresses, secrets, or machine details in
    any file. The author is `trueseat`.
4.  Name no model in a file. Only a commit trailer may name one.
5.  Give a source and the date it was read for each fact about another
    product. Say so when a statement was not tried.
6.  Do not copy code from Webview Kiosk (AGPL-3.0). Dependencies have a
    permissive licence.
7.  The tablets' paths follow the app. Before you change `src/device.rs`,
    read [the protocol](docs/tablet-protocol.md). **Never answer a tablet with
    401 or 403:** it erases itself.
8.  Never log or show a PIN, password, key or token.
9.  A new command goes into `src/catalog.rs` and `docs/agent-guide.md`.
10. Before you finish: `cargo fmt --check`,
    `cargo clippy --all-targets -- -D warnings`, `cargo test`.
11. Write plain, simple English in short sentences.
