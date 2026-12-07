# Third-party notices

## ArknightsCostBarRuler

Adapted from ArknightsCostBarRuler (MIT License, Copyright (c) 2025 Z_06).
The WGC capture, window lookup, fp24 engine and cost-bar analysis modules in
`crates/observe` use the following license.

MIT License

Copyright (c) 2025 Z_06

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
## PNG encoding

The observe crate uses `png` 0.18.1 (MIT OR Apache-2.0). Its locked Rust
dependencies `bitflags`, `cfg-if`, `crc32fast`, `fdeflate` and `flate2`
offer MIT OR Apache-2.0. `miniz_oxide` (0.8.9 and 0.9.1) offers MIT OR Zlib
OR Apache-2.0, `adler2` offers 0BSD OR MIT OR Apache-2.0, and
`simd-adler32` uses MIT. External MAA resource files are loaded at runtime.

## Runtime reports

The runtime uses the workspace's existing `serde_json` dependency (MIT OR
Apache-2.0) for reports and the diagnostic CLI.

## MCP transport and offline protocol tests

M5 reuses the workspace's locked `serde` (including its derive support) and
`serde_json`, both MIT OR Apache-2.0, for snapshots, action receipts, schemas,
JSON-RPC and audit records. The protocol integration tests decode screenshots
with the existing `png` crate listed above. The stdio dispatcher, Base64
encoder and restart controller are original MIT-licensed code. No additional
third-party packages or runtime services are required.

M6 uses the already locked `windows-sys` crate (MIT OR Apache-2.0) with
the Win32_Security_Cryptography feature to call the system RNG. The HTTP
transport, stdio proxy, navigation and normalized grid add no new packages.

## Windows game HUD

The M7 event model and overlay are original MIT-licensed code. The renderer
calls Windows User32, GDI and Kernel32 through the already locked
`windows-sys` 0.61.2 (MIT OR Apache-2.0). Microsoft YaHei UI is requested
from the host font collection. M7 adds zero third-party packages or bundled
fonts. HTTP enables the HUD by default. The service accepts `--hud` and
`--no-hud` as documented in the [HUD verification guide](docs/MCP_USAGE.md#浮窗实机验收).

## Standalone map data and compression

The stage-data release packages maps from [yuanyan3060/Arknights-Tile-Pos](https://github.com/yuanyan3060/Arknights-Tile-Pos).
Copyright (c) 2022 yuanyan3060. These maps use the MIT License printed above.
The data release includes the upstream license as `LICENSE-stage-data.txt`.
Users may also read their existing local MAA resource directory.

The observe crate uses the already locked `flate2` 1.1.11 (MIT OR Apache-2.0)
with its Rust backend for stage-pack and intel-pack gzip encoding and decoding. The SHA-256
implementation uses the Rust standard library. Online synchronization invokes
the system curl executable.

## Optional combat intelligence packs

The `intel_*` tools and `pack-intel` / `sync-intel` commands add zero new third-party
Rust crates and commit no game data into this repository. Users and the optional
`intel-data` workflow build filtered `intel-pack.json.gz` bundles at runtime from
external [Kengxxiao/ArknightsGameData](https://github.com/Kengxxiao/ArknightsGameData)
checkouts or fall back to local MAA resource directories.

## mimalloc

The MCP executable uses mimalloc under the MIT License printed above.
Copyright (c) Microsoft Corporation. The bundled allocator notice reads
“Copyright (c) 2018-2025 Microsoft Corporation, Daan Leijen”.
The Rust bindings `mimalloc` 0.1.52 and `libmimalloc-sys` 0.1.49 are
MIT-licensed, Copyright 2019 Octavian Oncescu. Their locked build dependencies
`cc` 1.13.0, `find-msvc-tools` 0.1.17 and `shlex` 2.0.1 are licensed under
MIT OR Apache-2.0.
