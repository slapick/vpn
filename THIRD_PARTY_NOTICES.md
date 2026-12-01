# Third-party notices

SlapVPN (the client source code in this repository) is licensed under the MIT License,
see [LICENSE](../LICENSE).

This product bundles or downloads the following third-party components.

---

## sing-box — GPL-3.0-or-later

- Project: https://github.com/SagerNet/sing-box
- License: **GNU General Public License v3.0 or later** (GPL-3.0-or-later)
- Full text: `licenses/sing-box-GPL-3.0.txt` (installed to `<install dir>\licenses\sing-box-GPL-3.0.txt`)
- Source code: https://github.com/SagerNet/sing-box
- Pinned version: **1.11.15** (downloaded by `scripts/fetch-sing-box.ps1`, never committed)

### How sing-box is used

`sing-box.exe` is **not** linked into SlapVPN and is **not** modified. It is distributed as a
separate executable ("sidecar") that the client starts as a child process:

```text
sing-box run -c %APPDATA%\com.slapick.vpn\singbox\config.json --disable-color
```

The client writes a configuration file, starts the process, reads its logs and stops it by
closing its stdin. Because the two programs are separate works, the MIT-licensed client is not a
derivative work of sing-box. sing-box itself remains fully covered by the GPL: if you
redistribute the bundled executable, you must comply with GPL-3.0 (including offering the
corresponding source code, which is available at the URL above).

If you build SlapVPN from source you fetch the official release binary yourself with
`scripts/fetch-sing-box.ps1`; no GPL-licensed code is contained in this repository.

---

## Tauri — MIT OR Apache-2.0

- Project: https://github.com/tauri-apps/tauri
- License: MIT OR Apache-2.0

Used as the desktop application framework (Rust shell + WebView2 window, commands, tray).

## Svelte — MIT

- Project: https://github.com/sveltejs/svelte
- License: MIT

Used for the user interface.

## Other Rust crates

The Rust dependencies are declared in the `Cargo.toml` files. Their licenses (predominantly
MIT/Apache-2.0) can be listed with:

```powershell
cargo install cargo-license
cargo license --avoid-dev-deps
```

## Other npm packages

See `apps/desktop/package-lock.json`; run `npx license-checker --summary` for a report.

---

## Trademarks

Windows, WebView2 and Visual Studio are trademarks of Microsoft Corporation. All other
trademarks are the property of their respective owners.
