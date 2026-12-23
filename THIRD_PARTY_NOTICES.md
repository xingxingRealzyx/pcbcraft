# Third-party notices

The build obtains dependencies separately. The macOS preview contains compiled dependencies. SOURCE.txt in that preview identifies the corresponding source revision and bundled solver.
The table includes every external Cargo package in Cargo.lock (including test and target-specific dependencies) and production npm dependencies in frontend/package-lock.json. Each package retains its own license terms. Identical texts share a file. If the package did not ship a top-level license file, the index includes an upstream notice or an applicable standard license text. Review the corresponding upstream sources before distributing a compiled product.

Bundled Newstroke glyphs are credited in [NEWSTROKE-LICENSE.txt](crates/pcb-render/assets/NEWSTROKE-LICENSE.txt). The optional STEP import uses [occt-import-js](https://github.com/kovacsv/occt-import-js) and [Open CASCADE Technology](https://dev.opencascade.org/resources/licensing). The macOS preview includes the WebAssembly build of occt-import-js 0.0.23. See [its build instructions and source](https://github.com/kovacsv/occt-import-js/tree/c2148e54b456b571238d35cac037d304053d64b2), [the pinned OCCT source](https://github.com/Open-Cascade-SAS/OCCT/tree/d2abb6d844231cb8f29be6894440874a4700e4a5), [LGPL-2.1](third-party/LICENSE_LGPL_21.txt) and the [OCCT exception](third-party/OCCT_LGPL_EXCEPTION.txt). To rebuild the app with a modified STEP reader, run npm ci in frontend, replace the generated JS and WASM under node_modules/occt-import-js/dist, then rebuild the desktop target using the source instructions.

| Source | Package | Declared license | Texts |
|---|---|---|---|
| Cargo | [ab_glyph 0.2.32](https://crates.io/crates/ab_glyph/0.2.32) | Apache-2.0 | [4bf96504d6e8](third-party/4bf96504d6e8.txt) |
| Cargo | [ab_glyph_rasterizer 0.1.10](https://crates.io/crates/ab_glyph_rasterizer/0.1.10) | Apache-2.0 | [4bf96504d6e8](third-party/4bf96504d6e8.txt) |
| Cargo | [adler2 2.0.1](https://crates.io/crates/adler2/2.0.1) | 0BSD OR MIT OR Apache-2.0 | [a21c914647d3](third-party/a21c914647d3.txt), [1bc86297d032](third-party/1bc86297d032.txt), [30fefc3a7d6a](third-party/30fefc3a7d6a.txt) |
| Cargo | [ahash 0.8.12](https://crates.io/crates/ahash/0.8.12) | MIT OR Apache-2.0 | [954f335b8baf](third-party/954f335b8baf.txt), [d03325792f3d](third-party/d03325792f3d.txt) |
| Cargo | [aho-corasick 1.1.5](https://crates.io/crates/aho-corasick/1.1.5) | Unlicense OR MIT | [65314a6c9668](third-party/65314a6c9668.txt), [154c1af2b38e](third-party/154c1af2b38e.txt), [ca2abdf69588](third-party/ca2abdf69588.txt) |
| Cargo | [alloc-no-stdlib 2.0.4](https://crates.io/crates/alloc-no-stdlib/2.0.4) | BSD-3-Clause | [6c91ec82929f](third-party/6c91ec82929f.txt) |
| Cargo | [alloc-stdlib 0.2.4](https://crates.io/crates/alloc-stdlib/0.2.4) | BSD-3-Clause | [6c91ec82929f](third-party/6c91ec82929f.txt) |
| Cargo | [allocator-api2 0.2.21](https://crates.io/crates/allocator-api2/0.2.21) | MIT OR Apache-2.0 | [85ad950cce87](third-party/85ad950cce87.txt), [30fefc3a7d6a](third-party/30fefc3a7d6a.txt) |
| Cargo | [android-activity 0.6.1](https://crates.io/crates/android-activity/0.6.1) | MIT OR Apache-2.0 | [faca03d76db6](third-party/faca03d76db6.txt), [4bf96504d6e8](third-party/4bf96504d6e8.txt), [1847e0e06981](third-party/1847e0e06981.txt) |
| Cargo | [android-properties 0.2.2](https://crates.io/crates/android-properties/0.2.2) | MIT | [2493da6dbf29](third-party/2493da6dbf29.txt) |
| Cargo | [android_system_properties 0.1.6](https://crates.io/crates/android_system_properties/0.1.6) | MIT OR Apache-2.0 | [dd0815108f8e](third-party/dd0815108f8e.txt), [af6e2a74133b](third-party/af6e2a74133b.txt) |
| Cargo | [anstream 1.0.0](https://crates.io/crates/anstream/1.0.0) | MIT OR Apache-2.0 | [6dc0e068dcf3](third-party/6dc0e068dcf3.txt), [4498464c2864](third-party/4498464c2864.txt) |
| Cargo | [anstyle 1.0.14](https://crates.io/crates/anstyle/1.0.14) | MIT OR Apache-2.0 | [6dc0e068dcf3](third-party/6dc0e068dcf3.txt), [4498464c2864](third-party/4498464c2864.txt) |
| Cargo | [anstyle-parse 1.0.0](https://crates.io/crates/anstyle-parse/1.0.0) | MIT OR Apache-2.0 | [6dc0e068dcf3](third-party/6dc0e068dcf3.txt), [4498464c2864](third-party/4498464c2864.txt) |
| Cargo | [anstyle-query 1.1.5](https://crates.io/crates/anstyle-query/1.1.5) | MIT OR Apache-2.0 | [6dc0e068dcf3](third-party/6dc0e068dcf3.txt), [4498464c2864](third-party/4498464c2864.txt) |
| Cargo | [anstyle-wincon 3.0.11](https://crates.io/crates/anstyle-wincon/3.0.11) | MIT OR Apache-2.0 | [6dc0e068dcf3](third-party/6dc0e068dcf3.txt), [4498464c2864](third-party/4498464c2864.txt) |
| Cargo | [anyhow 1.0.105](https://crates.io/crates/anyhow/1.0.105) | MIT OR Apache-2.0 | [85ad950cce87](third-party/85ad950cce87.txt), [30fefc3a7d6a](third-party/30fefc3a7d6a.txt) |
| Cargo | [arbitrary 1.5.0](https://crates.io/crates/arbitrary/1.5.0) | MIT OR Apache-2.0 | [954f335b8baf](third-party/954f335b8baf.txt), [66a2ea9ed607](third-party/66a2ea9ed607.txt) |
| Cargo | [arrayref 0.3.9](https://crates.io/crates/arrayref/0.3.9) | BSD-2-Clause | [112d1beb5fcb](third-party/112d1beb5fcb.txt) |
| Cargo | [arrayvec 0.7.8](https://crates.io/crates/arrayvec/0.7.8) | MIT OR Apache-2.0 | [954f335b8baf](third-party/954f335b8baf.txt), [92c666480f81](third-party/92c666480f81.txt) |
| Cargo | [as-raw-xcb-connection 1.0.1](https://crates.io/crates/as-raw-xcb-connection/1.0.1) | MIT OR Apache-2.0 | [283ea6cc2997](third-party/283ea6cc2997.txt), [5de94d6e6075](third-party/5de94d6e6075.txt) |
| Cargo | [ascii 1.1.0](https://crates.io/crates/ascii/1.1.0) | Apache-2.0 OR MIT | [e07c56fea52c](third-party/e07c56fea52c.txt), [46684c22dcda](third-party/46684c22dcda.txt) |
| Cargo | [ash 0.38.0+1.3.281](https://crates.io/crates/ash/0.38.0+1.3.281) | MIT OR Apache-2.0 | [d1c73a99eb11](third-party/d1c73a99eb11.txt), [14bcf8625560](third-party/14bcf8625560.txt) |
| Cargo | [ashpd 0.11.1](https://crates.io/crates/ashpd/0.11.1) | MIT | [28f22dc50ebc](third-party/28f22dc50ebc.txt) |
| Cargo | [async-broadcast 0.7.2](https://crates.io/crates/async-broadcast/0.7.2) | MIT OR Apache-2.0 | [a7c537a25fc8](third-party/a7c537a25fc8.txt), [48d36a6709db](third-party/48d36a6709db.txt) |
| Cargo | [async-channel 2.5.0](https://crates.io/crates/async-channel/2.5.0) | Apache-2.0 OR MIT | [954f335b8baf](third-party/954f335b8baf.txt), [30fefc3a7d6a](third-party/30fefc3a7d6a.txt) |
| Cargo | [async-executor 1.14.1](https://crates.io/crates/async-executor/1.14.1) | Apache-2.0 OR MIT | [954f335b8baf](third-party/954f335b8baf.txt), [30fefc3a7d6a](third-party/30fefc3a7d6a.txt) |
| Cargo | [async-fs 2.3.0](https://crates.io/crates/async-fs/2.3.0) | Apache-2.0 OR MIT | [954f335b8baf](third-party/954f335b8baf.txt), [30fefc3a7d6a](third-party/30fefc3a7d6a.txt) |
| Cargo | [async-io 2.6.0](https://crates.io/crates/async-io/2.6.0) | Apache-2.0 OR MIT | [954f335b8baf](third-party/954f335b8baf.txt), [30fefc3a7d6a](third-party/30fefc3a7d6a.txt) |
| Cargo | [async-lock 3.5.0](https://crates.io/crates/async-lock/3.5.0) | Apache-2.0 OR MIT | [954f335b8baf](third-party/954f335b8baf.txt), [30fefc3a7d6a](third-party/30fefc3a7d6a.txt) |
| Cargo | [async-net 2.0.0](https://crates.io/crates/async-net/2.0.0) | Apache-2.0 OR MIT | [954f335b8baf](third-party/954f335b8baf.txt), [30fefc3a7d6a](third-party/30fefc3a7d6a.txt) |
| Cargo | [async-process 2.6.0](https://crates.io/crates/async-process/2.6.0) | Apache-2.0 OR MIT | [954f335b8baf](third-party/954f335b8baf.txt), [30fefc3a7d6a](third-party/30fefc3a7d6a.txt) |
| Cargo | [async-recursion 1.2.0](https://crates.io/crates/async-recursion/1.2.0) | MIT OR Apache-2.0 | [954f335b8baf](third-party/954f335b8baf.txt), [30fefc3a7d6a](third-party/30fefc3a7d6a.txt) |
| Cargo | [async-signal 0.2.15](https://crates.io/crates/async-signal/0.2.15) | Apache-2.0 OR MIT | [954f335b8baf](third-party/954f335b8baf.txt), [30fefc3a7d6a](third-party/30fefc3a7d6a.txt) |
| Cargo | [async-task 4.8.0](https://crates.io/crates/async-task/4.8.0) | Apache-2.0 OR MIT | [954f335b8baf](third-party/954f335b8baf.txt), [30fefc3a7d6a](third-party/30fefc3a7d6a.txt) |
| Cargo | [async-trait 0.1.92](https://crates.io/crates/async-trait/0.1.92) | MIT OR Apache-2.0 | [85ad950cce87](third-party/85ad950cce87.txt), [30fefc3a7d6a](third-party/30fefc3a7d6a.txt) |
| Cargo | [atk 0.18.2](https://crates.io/crates/atk/0.18.2) | MIT | [410f62c80f1b](third-party/410f62c80f1b.txt), [21a2121221d2](third-party/21a2121221d2.txt) |
| Cargo | [atk-sys 0.18.2](https://crates.io/crates/atk-sys/0.18.2) | MIT | [21a2121221d2](third-party/21a2121221d2.txt) |
| Cargo | [atomic-waker 1.1.2](https://crates.io/crates/atomic-waker/1.1.2) | Apache-2.0 OR MIT | [954f335b8baf](third-party/954f335b8baf.txt), [30fefc3a7d6a](third-party/30fefc3a7d6a.txt), [20746cc8a2fd](third-party/20746cc8a2fd.txt) |
| Cargo | [autocfg 1.5.1](https://crates.io/crates/autocfg/1.5.1) | Apache-2.0 OR MIT | [954f335b8baf](third-party/954f335b8baf.txt), [99afaa30c178](third-party/99afaa30c178.txt) |
| Cargo | [base64 0.21.7](https://crates.io/crates/base64/0.21.7) | MIT OR Apache-2.0 | [954f335b8baf](third-party/954f335b8baf.txt), [6a8da4c78c72](third-party/6a8da4c78c72.txt) |
| Cargo | [base64 0.22.1](https://crates.io/crates/base64/0.22.1) | MIT OR Apache-2.0 | [954f335b8baf](third-party/954f335b8baf.txt), [6a8da4c78c72](third-party/6a8da4c78c72.txt) |
| Cargo | [base64 0.23.1](https://crates.io/crates/base64/0.23.1) | MIT OR Apache-2.0 | [954f335b8baf](third-party/954f335b8baf.txt), [2ff8d9734312](third-party/2ff8d9734312.txt) |
| Cargo | [bit-set 0.10.0](https://crates.io/crates/bit-set/0.10.0) | Apache-2.0 OR MIT | [7e1b38c60796](third-party/7e1b38c60796.txt), [bfa628d75499](third-party/bfa628d75499.txt) |
| Cargo | [bit-set 0.8.0](https://crates.io/crates/bit-set/0.8.0) | Apache-2.0 OR MIT | [7e1b38c60796](third-party/7e1b38c60796.txt), [4c4e6eed8b86](third-party/4c4e6eed8b86.txt) |
| Cargo | [bit-vec 0.8.0](https://crates.io/crates/bit-vec/0.8.0) | Apache-2.0 OR MIT | [7e1b38c60796](third-party/7e1b38c60796.txt), [4c4e6eed8b86](third-party/4c4e6eed8b86.txt) |
| Cargo | [bit-vec 0.9.1](https://crates.io/crates/bit-vec/0.9.1) | Apache-2.0 OR MIT | [7e1b38c60796](third-party/7e1b38c60796.txt), [4c4e6eed8b86](third-party/4c4e6eed8b86.txt) |
| Cargo | [bitflags 1.3.2](https://crates.io/crates/bitflags/1.3.2) | MIT/Apache-2.0 | [954f335b8baf](third-party/954f335b8baf.txt), [14435fbcd271](third-party/14435fbcd271.txt) |
| Cargo | [bitflags 2.13.2](https://crates.io/crates/bitflags/2.13.2) | MIT OR Apache-2.0 | [954f335b8baf](third-party/954f335b8baf.txt), [14435fbcd271](third-party/14435fbcd271.txt) |
| Cargo | [block-buffer 0.10.4](https://crates.io/crates/block-buffer/0.10.4) | MIT OR Apache-2.0 | [e8541ea93f02](third-party/e8541ea93f02.txt), [5ff5253f2cb9](third-party/5ff5253f2cb9.txt) |
| Cargo | [block2 0.5.1](https://crates.io/crates/block2/0.5.1) | MIT | [20712cc56fa0](third-party/20712cc56fa0.txt) |
| Cargo | [block2 0.6.2](https://crates.io/crates/block2/0.6.2) | MIT | [20712cc56fa0](third-party/20712cc56fa0.txt), [1aa0a3422448](third-party/1aa0a3422448.txt) |
| Cargo | [blocking 1.7.0](https://crates.io/crates/blocking/1.7.0) | Apache-2.0 OR MIT | [954f335b8baf](third-party/954f335b8baf.txt), [30fefc3a7d6a](third-party/30fefc3a7d6a.txt) |
| Cargo | [brotli 8.0.4](https://crates.io/crates/brotli/8.0.4) | BSD-3-Clause AND MIT | [6c91ec82929f](third-party/6c91ec82929f.txt), [2a57418d6b10](third-party/2a57418d6b10.txt) |
| Cargo | [brotli-decompressor 5.0.3](https://crates.io/crates/brotli-decompressor/5.0.3) | BSD-3-Clause/MIT | [6c91ec82929f](third-party/6c91ec82929f.txt) |
| Cargo | [bumpalo 3.20.3](https://crates.io/crates/bumpalo/3.20.3) | MIT OR Apache-2.0 | [954f335b8baf](third-party/954f335b8baf.txt), [5662394bebb1](third-party/5662394bebb1.txt) |
| Cargo | [bytemuck 1.25.2](https://crates.io/crates/bytemuck/1.25.2) | Zlib OR Apache-2.0 OR MIT | [0e3cbff251c1](third-party/0e3cbff251c1.txt), [dfbd1c2a36dc](third-party/dfbd1c2a36dc.txt), [943f36fd309f](third-party/943f36fd309f.txt) |
| Cargo | [bytemuck_derive 1.12.1](https://crates.io/crates/bytemuck_derive/1.12.1) | Zlib OR Apache-2.0 OR MIT | [0e3cbff251c1](third-party/0e3cbff251c1.txt), [dfbd1c2a36dc](third-party/dfbd1c2a36dc.txt), [943f36fd309f](third-party/943f36fd309f.txt) |
| Cargo | [byteorder 1.5.1](https://crates.io/crates/byteorder/1.5.1) | Unlicense OR MIT | [65314a6c9668](third-party/65314a6c9668.txt), [154c1af2b38e](third-party/154c1af2b38e.txt), [ca2abdf69588](third-party/ca2abdf69588.txt) |
| Cargo | [bytes 1.12.1](https://crates.io/crates/bytes/1.12.1) | MIT | [51f778ffff2c](third-party/51f778ffff2c.txt) |
| Cargo | [cairo-rs 0.18.5](https://crates.io/crates/cairo-rs/0.18.5) | MIT | [410f62c80f1b](third-party/410f62c80f1b.txt), [21a2121221d2](third-party/21a2121221d2.txt) |
| Cargo | [cairo-sys-rs 0.18.2](https://crates.io/crates/cairo-sys-rs/0.18.2) | MIT | [21a2121221d2](third-party/21a2121221d2.txt) |
| Cargo | [calloop 0.13.0](https://crates.io/crates/calloop/0.13.0) | MIT | [13c0147abe1c](third-party/13c0147abe1c.txt) |
| Cargo | [calloop-wayland-source 0.3.0](https://crates.io/crates/calloop-wayland-source/0.3.0) | MIT | [e7ed841a425b](third-party/e7ed841a425b.txt) |
| Cargo | [camino 1.2.6](https://crates.io/crates/camino/1.2.6) | MIT OR Apache-2.0 | [954f335b8baf](third-party/954f335b8baf.txt), [30fefc3a7d6a](third-party/30fefc3a7d6a.txt) |
| Cargo | [cargo-platform 0.1.9](https://crates.io/crates/cargo-platform/0.1.9) | MIT OR Apache-2.0 | [1bc86297d032](third-party/1bc86297d032.txt), [30fefc3a7d6a](third-party/30fefc3a7d6a.txt) |
| Cargo | [cargo-platform 0.3.0](https://crates.io/crates/cargo-platform/0.3.0) | MIT OR Apache-2.0 | [1bc86297d032](third-party/1bc86297d032.txt), [30fefc3a7d6a](third-party/30fefc3a7d6a.txt) |
| Cargo | [cargo_metadata 0.19.2](https://crates.io/crates/cargo_metadata/0.19.2) | MIT | [30fefc3a7d6a](third-party/30fefc3a7d6a.txt) |
| Cargo | [cargo_metadata 0.23.1](https://crates.io/crates/cargo_metadata/0.23.1) | MIT | [30fefc3a7d6a](third-party/30fefc3a7d6a.txt) |
| Cargo | [cargo_toml 0.22.3](https://crates.io/crates/cargo_toml/0.22.3) | Apache-2.0 OR MIT | [fa4363848a0f](third-party/fa4363848a0f.txt) |
| Cargo | [cc 1.8.0](https://crates.io/crates/cc/1.8.0) | MIT OR Apache-2.0 | [954f335b8baf](third-party/954f335b8baf.txt), [84e1bbfebd74](third-party/84e1bbfebd74.txt) |
| Cargo | [cesu8 1.1.0](https://crates.io/crates/cesu8/1.1.0) | Apache-2.0/MIT | [9691fb0518c7](third-party/9691fb0518c7.txt) |
| Cargo | [cfb 0.7.3](https://crates.io/crates/cfb/0.7.3) | MIT | [3ce3e2561c6a](third-party/3ce3e2561c6a.txt) |
| Cargo | [cfg-expr 0.15.8](https://crates.io/crates/cfg-expr/0.15.8) | MIT OR Apache-2.0 | [7e1b38c60796](third-party/7e1b38c60796.txt), [6d182023b788](third-party/6d182023b788.txt) |
| Cargo | [cfg-if 1.0.5](https://crates.io/crates/cfg-if/1.0.5) | MIT OR Apache-2.0 | [954f335b8baf](third-party/954f335b8baf.txt), [84e1bbfebd74](third-party/84e1bbfebd74.txt) |
| Cargo | [cfg_aliases 0.2.2](https://crates.io/crates/cfg_aliases/0.2.2) | MIT | [48513346d335](third-party/48513346d335.txt) |
| Cargo | [chrono 0.4.45](https://crates.io/crates/chrono/0.4.45) | MIT OR Apache-2.0 | [ce4a94c006fa](third-party/ce4a94c006fa.txt) |
| Cargo | [chunked_transfer 1.5.0](https://crates.io/crates/chunked_transfer/1.5.0) | MIT OR Apache-2.0 | [954f335b8baf](third-party/954f335b8baf.txt), [60a4acac640f](third-party/60a4acac640f.txt) |
| Cargo | [clap 4.6.7](https://crates.io/crates/clap/4.6.7) | MIT OR Apache-2.0 | [9b689eac99cd](third-party/9b689eac99cd.txt), [4498464c2864](third-party/4498464c2864.txt) |
| Cargo | [clap_builder 4.6.7](https://crates.io/crates/clap_builder/4.6.7) | MIT OR Apache-2.0 | [9b689eac99cd](third-party/9b689eac99cd.txt), [4498464c2864](third-party/4498464c2864.txt) |
| Cargo | [clap_derive 4.6.7](https://crates.io/crates/clap_derive/4.6.7) | MIT OR Apache-2.0 | [9b689eac99cd](third-party/9b689eac99cd.txt), [4498464c2864](third-party/4498464c2864.txt) |
| Cargo | [clap_lex 1.1.1](https://crates.io/crates/clap_lex/1.1.1) | MIT OR Apache-2.0 | [9b689eac99cd](third-party/9b689eac99cd.txt), [4498464c2864](third-party/4498464c2864.txt) |
| Cargo | [clipper2-rust 2.0.2](https://crates.io/crates/clipper2-rust/2.0.2) | BSL-1.0 | [8d8291caf1ce](third-party/8d8291caf1ce.txt) |
| Cargo | [codespan-reporting 0.13.1](https://crates.io/crates/codespan-reporting/0.13.1) | Apache-2.0 | [283ea6cc2997](third-party/283ea6cc2997.txt) |
| Cargo | [colorchoice 1.0.5](https://crates.io/crates/colorchoice/1.0.5) | MIT OR Apache-2.0 | [6dc0e068dcf3](third-party/6dc0e068dcf3.txt), [4498464c2864](third-party/4498464c2864.txt) |
| Cargo | [combine 4.6.9](https://crates.io/crates/combine/4.6.9) | MIT | [a8d7d8157c71](third-party/a8d7d8157c71.txt) |
| Cargo | [concurrent-queue 2.5.0](https://crates.io/crates/concurrent-queue/2.5.0) | Apache-2.0 OR MIT | [954f335b8baf](third-party/954f335b8baf.txt), [30fefc3a7d6a](third-party/30fefc3a7d6a.txt) |
| Cargo | [cookie 0.18.3](https://crates.io/crates/cookie/0.18.3) | MIT OR Apache-2.0 | [c859d211879e](third-party/c859d211879e.txt), [47c8d25246e6](third-party/47c8d25246e6.txt) |
| Cargo | [core-foundation 0.10.1](https://crates.io/crates/core-foundation/0.10.1) | MIT OR Apache-2.0 | [954f335b8baf](third-party/954f335b8baf.txt), [3bfacc197ff2](third-party/3bfacc197ff2.txt) |
| Cargo | [core-foundation 0.9.4](https://crates.io/crates/core-foundation/0.9.4) | MIT OR Apache-2.0 | [954f335b8baf](third-party/954f335b8baf.txt), [3bfacc197ff2](third-party/3bfacc197ff2.txt) |
| Cargo | [core-foundation-sys 0.8.7](https://crates.io/crates/core-foundation-sys/0.8.7) | MIT OR Apache-2.0 | [954f335b8baf](third-party/954f335b8baf.txt), [3bfacc197ff2](third-party/3bfacc197ff2.txt) |
| Cargo | [core-graphics 0.23.2](https://crates.io/crates/core-graphics/0.23.2) | MIT OR Apache-2.0 | [537db9073524](third-party/537db9073524.txt), [954f335b8baf](third-party/954f335b8baf.txt), [3bfacc197ff2](third-party/3bfacc197ff2.txt) |
| Cargo | [core-graphics 0.25.0](https://crates.io/crates/core-graphics/0.25.0) | MIT OR Apache-2.0 | [537db9073524](third-party/537db9073524.txt), [954f335b8baf](third-party/954f335b8baf.txt), [3bfacc197ff2](third-party/3bfacc197ff2.txt) |
| Cargo | [core-graphics-types 0.1.3](https://crates.io/crates/core-graphics-types/0.1.3) | MIT OR Apache-2.0 | [954f335b8baf](third-party/954f335b8baf.txt), [3bfacc197ff2](third-party/3bfacc197ff2.txt) |
| Cargo | [core-graphics-types 0.2.0](https://crates.io/crates/core-graphics-types/0.2.0) | MIT OR Apache-2.0 | [954f335b8baf](third-party/954f335b8baf.txt), [3bfacc197ff2](third-party/3bfacc197ff2.txt) |
| Cargo | [core_maths 0.1.1](https://crates.io/crates/core_maths/0.1.1) | MIT | [9ebf8c4cc0b7](third-party/9ebf8c4cc0b7.txt) |
| Cargo | [cpufeatures 0.2.17](https://crates.io/crates/cpufeatures/0.2.17) | MIT OR Apache-2.0 | [e8541ea93f02](third-party/e8541ea93f02.txt), [6334e52844d6](third-party/6334e52844d6.txt) |
| Cargo | [crc32fast 1.5.2](https://crates.io/crates/crc32fast/1.5.2) | MIT OR Apache-2.0 | [6dc0e068dcf3](third-party/6dc0e068dcf3.txt), [9599127e421e](third-party/9599127e421e.txt) |
| Cargo | [crossbeam-channel 0.5.17](https://crates.io/crates/crossbeam-channel/0.5.17) | MIT OR Apache-2.0 | [954f335b8baf](third-party/954f335b8baf.txt), [5a7d13c6710c](third-party/5a7d13c6710c.txt), [d10fa7c720bc](third-party/d10fa7c720bc.txt) |
| Cargo | [crossbeam-utils 0.8.23](https://crates.io/crates/crossbeam-utils/0.8.23) | MIT OR Apache-2.0 | [954f335b8baf](third-party/954f335b8baf.txt), [5a7d13c6710c](third-party/5a7d13c6710c.txt) |
| Cargo | [crunchy 0.2.4](https://crates.io/crates/crunchy/0.2.4) | MIT | [e35e8f8a37b5](third-party/e35e8f8a37b5.txt) |
| Cargo | [crypto-common 0.1.7](https://crates.io/crates/crypto-common/0.1.7) | MIT OR Apache-2.0 | [e8541ea93f02](third-party/e8541ea93f02.txt), [692b1604961d](third-party/692b1604961d.txt) |
| Cargo | [cssparser 0.36.0](https://crates.io/crates/cssparser/0.36.0) | MPL-2.0 | [c76f740d1521](third-party/c76f740d1521.txt) |
| Cargo | [cssparser-macros 0.6.1](https://crates.io/crates/cssparser-macros/0.6.1) | MPL-2.0 | [c76f740d1521](third-party/c76f740d1521.txt) |
| Cargo | [ctor 0.8.0](https://crates.io/crates/ctor/0.8.0) | Apache-2.0 OR MIT | [6dc0e068dcf3](third-party/6dc0e068dcf3.txt), [bccaa8b6c09f](third-party/bccaa8b6c09f.txt) |
| Cargo | [ctor-proc-macro 0.0.7](https://crates.io/crates/ctor-proc-macro/0.0.7) | Apache-2.0 OR MIT | [6dc0e068dcf3](third-party/6dc0e068dcf3.txt), [bccaa8b6c09f](third-party/bccaa8b6c09f.txt) |
| Cargo | [cursor-icon 1.2.0](https://crates.io/crates/cursor-icon/1.2.0) | MIT OR Apache-2.0 OR Zlib | [756c9f923fd9](third-party/756c9f923fd9.txt), [0e4063eaaed0](third-party/0e4063eaaed0.txt), [3d51f0acff0e](third-party/3d51f0acff0e.txt) |
| Cargo | [darling 0.21.3](https://crates.io/crates/darling/0.21.3) | MIT | [cc8f3c8ab396](third-party/cc8f3c8ab396.txt) |
| Cargo | [darling_core 0.21.3](https://crates.io/crates/darling_core/0.21.3) | MIT | [cc8f3c8ab396](third-party/cc8f3c8ab396.txt) |
| Cargo | [darling_macro 0.21.3](https://crates.io/crates/darling_macro/0.21.3) | MIT | [cc8f3c8ab396](third-party/cc8f3c8ab396.txt) |
| Cargo | [data-url 0.3.2](https://crates.io/crates/data-url/0.3.2) | MIT OR Apache-2.0 | [954f335b8baf](third-party/954f335b8baf.txt), [7a8093fb4a93](third-party/7a8093fb4a93.txt) |
| Cargo | [dbus 0.9.12](https://crates.io/crates/dbus/0.9.12) | Apache-2.0/MIT | [8d2ca3a111ce](third-party/8d2ca3a111ce.txt), [de3911c2d98c](third-party/de3911c2d98c.txt) |
| Cargo | [deranged 0.5.9](https://crates.io/crates/deranged/0.5.9) | MIT OR Apache-2.0 | [b4839ecf405b](third-party/b4839ecf405b.txt), [1b66e3be6894](third-party/1b66e3be6894.txt) |
| Cargo | [derive_arbitrary 1.5.0](https://crates.io/crates/derive_arbitrary/1.5.0) | MIT OR Apache-2.0 | [954f335b8baf](third-party/954f335b8baf.txt), [66a2ea9ed607](third-party/66a2ea9ed607.txt) |
| Cargo | [derive_more 2.1.1](https://crates.io/crates/derive_more/2.1.1) | MIT | [4a4d43f3f90d](third-party/4a4d43f3f90d.txt) |
| Cargo | [derive_more-impl 2.1.1](https://crates.io/crates/derive_more-impl/2.1.1) | MIT | [4a4d43f3f90d](third-party/4a4d43f3f90d.txt) |
| Cargo | [digest 0.10.7](https://crates.io/crates/digest/0.10.7) | MIT OR Apache-2.0 | [e8541ea93f02](third-party/e8541ea93f02.txt), [9c5127ab88e8](third-party/9c5127ab88e8.txt) |
| Cargo | [dirs 6.0.0](https://crates.io/crates/dirs/6.0.0) | MIT OR Apache-2.0 | [74f1c9127a52](third-party/74f1c9127a52.txt), [f25a5b606859](third-party/f25a5b606859.txt) |
| Cargo | [dirs-sys 0.5.0](https://crates.io/crates/dirs-sys/0.5.0) | MIT OR Apache-2.0 | [74f1c9127a52](third-party/74f1c9127a52.txt), [f25a5b606859](third-party/f25a5b606859.txt) |
| Cargo | [dispatch 0.2.0](https://crates.io/crates/dispatch/0.2.0) | MIT | [20712cc56fa0](third-party/20712cc56fa0.txt) |
| Cargo | [dispatch2 0.3.1](https://crates.io/crates/dispatch2/0.3.1) | Zlib OR Apache-2.0 OR MIT | [20712cc56fa0](third-party/20712cc56fa0.txt), [1aa0a3422448](third-party/1aa0a3422448.txt) |
| Cargo | [displaydoc 0.2.7](https://crates.io/crates/displaydoc/0.2.7) | MIT OR Apache-2.0 | [954f335b8baf](third-party/954f335b8baf.txt), [30fefc3a7d6a](third-party/30fefc3a7d6a.txt) |
| Cargo | [dlib 0.5.3](https://crates.io/crates/dlib/0.5.3) | MIT | [10e5daea68c3](third-party/10e5daea68c3.txt) |
| Cargo | [dlopen2 0.8.2](https://crates.io/crates/dlopen2/0.8.2) | MIT | [26633be0c19e](third-party/26633be0c19e.txt) |
| Cargo | [dlopen2_derive 0.4.3](https://crates.io/crates/dlopen2_derive/0.4.3) | MIT | [26633be0c19e](third-party/26633be0c19e.txt) |
| Cargo | [document-features 0.2.12](https://crates.io/crates/document-features/0.2.12) | MIT OR Apache-2.0 | [c274f80372d9](third-party/c274f80372d9.txt), [431b0387e5da](third-party/431b0387e5da.txt) |
| Cargo | [dom_query 0.27.0](https://crates.io/crates/dom_query/0.27.0) | MIT | [7554701d1e74](third-party/7554701d1e74.txt) |
| Cargo | [downcast-rs 1.2.1](https://crates.io/crates/downcast-rs/1.2.1) | MIT/Apache-2.0 | [7e1b38c60796](third-party/7e1b38c60796.txt), [32979a7dea17](third-party/32979a7dea17.txt) |
| Cargo | [dpi 0.1.2](https://crates.io/crates/dpi/0.1.2) | Apache-2.0 AND MIT | [6dc0e068dcf3](third-party/6dc0e068dcf3.txt), [e07664cb9e31](third-party/e07664cb9e31.txt) |
| Cargo | [dtoa 1.0.11](https://crates.io/crates/dtoa/1.0.11) | MIT OR Apache-2.0 | [85ad950cce87](third-party/85ad950cce87.txt), [30fefc3a7d6a](third-party/30fefc3a7d6a.txt) |
| Cargo | [dtoa-short 0.3.5](https://crates.io/crates/dtoa-short/0.3.5) | MPL-2.0 | [4b89d4518bd1](third-party/4b89d4518bd1.txt) |
| Cargo | [dtor 0.3.0](https://crates.io/crates/dtor/0.3.0) | Apache-2.0 OR MIT | [6dc0e068dcf3](third-party/6dc0e068dcf3.txt), [bccaa8b6c09f](third-party/bccaa8b6c09f.txt) |
| Cargo | [dtor-proc-macro 0.0.6](https://crates.io/crates/dtor-proc-macro/0.0.6) | Apache-2.0 OR MIT | [6dc0e068dcf3](third-party/6dc0e068dcf3.txt), [bccaa8b6c09f](third-party/bccaa8b6c09f.txt) |
| Cargo | [dunce 1.0.5](https://crates.io/crates/dunce/1.0.5) | CC0-1.0 OR MIT-0 OR Apache-2.0 | [6d489af62926](third-party/6d489af62926.txt) |
| Cargo | [dyn-clone 1.0.20](https://crates.io/crates/dyn-clone/1.0.20) | MIT OR Apache-2.0 | [85ad950cce87](third-party/85ad950cce87.txt), [30fefc3a7d6a](third-party/30fefc3a7d6a.txt) |
| Cargo | [embed-resource 3.0.12](https://crates.io/crates/embed-resource/3.0.12) | MIT | [c4be15bd543a](third-party/c4be15bd543a.txt) |
| Cargo | [embed_plist 1.2.2](https://crates.io/crates/embed_plist/1.2.2) | MIT OR Apache-2.0 | [283ea6cc2997](third-party/283ea6cc2997.txt), [a29c4d8a8e7c](third-party/a29c4d8a8e7c.txt) |
| Cargo | [endi 1.1.1](https://crates.io/crates/endi/1.1.1) | MIT | [30fefc3a7d6a](third-party/30fefc3a7d6a.txt) |
| Cargo | [enumflags2 0.7.12](https://crates.io/crates/enumflags2/0.7.12) | MIT OR Apache-2.0 | [1f6efa554fb0](third-party/1f6efa554fb0.txt), [de561d2b653a](third-party/de561d2b653a.txt) |
| Cargo | [enumflags2_derive 0.7.12](https://crates.io/crates/enumflags2_derive/0.7.12) | MIT OR Apache-2.0 | [424707581767](third-party/424707581767.txt), [12a9724e2927](third-party/12a9724e2927.txt) |
| Cargo | [equivalent 1.0.3](https://crates.io/crates/equivalent/1.0.3) | Apache-2.0 OR MIT | [954f335b8baf](third-party/954f335b8baf.txt), [4428cd87371a](third-party/4428cd87371a.txt) |
| Cargo | [erased-serde 0.4.11](https://crates.io/crates/erased-serde/0.4.11) | MIT OR Apache-2.0 | [85ad950cce87](third-party/85ad950cce87.txt), [30fefc3a7d6a](third-party/30fefc3a7d6a.txt) |
| Cargo | [errno 0.3.14](https://crates.io/crates/errno/0.3.14) | MIT OR Apache-2.0 | [954f335b8baf](third-party/954f335b8baf.txt), [7f91c2a4eddb](third-party/7f91c2a4eddb.txt) |
| Cargo | [euclid 0.22.14](https://crates.io/crates/euclid/0.22.14) | MIT OR Apache-2.0 | [537db9073524](third-party/537db9073524.txt), [954f335b8baf](third-party/954f335b8baf.txt), [3bfacc197ff2](third-party/3bfacc197ff2.txt) |
| Cargo | [event-listener 5.4.2](https://crates.io/crates/event-listener/5.4.2) | Apache-2.0 OR MIT | [954f335b8baf](third-party/954f335b8baf.txt), [30fefc3a7d6a](third-party/30fefc3a7d6a.txt) |
| Cargo | [event-listener-strategy 0.5.4](https://crates.io/crates/event-listener-strategy/0.5.4) | Apache-2.0 OR MIT | [954f335b8baf](third-party/954f335b8baf.txt), [30fefc3a7d6a](third-party/30fefc3a7d6a.txt) |
| Cargo | [fallible-iterator 0.3.0](https://crates.io/crates/fallible-iterator/0.3.0) | MIT/Apache-2.0 | [6dc0e068dcf3](third-party/6dc0e068dcf3.txt), [2ff0b8901359](third-party/2ff0b8901359.txt) |
| Cargo | [fallible-streaming-iterator 0.1.9](https://crates.io/crates/fallible-streaming-iterator/0.1.9) | MIT/Apache-2.0 | [6dc0e068dcf3](third-party/6dc0e068dcf3.txt), [dfc632cd74cc](third-party/dfc632cd74cc.txt) |
| Cargo | [fastrand 2.5.0](https://crates.io/crates/fastrand/2.5.0) | Apache-2.0 OR MIT | [954f335b8baf](third-party/954f335b8baf.txt), [30fefc3a7d6a](third-party/30fefc3a7d6a.txt) |
| Cargo | [fdeflate 0.3.7](https://crates.io/crates/fdeflate/0.3.7) | MIT OR Apache-2.0 | [4bf96504d6e8](third-party/4bf96504d6e8.txt), [77949ead506e](third-party/77949ead506e.txt) |
| Cargo | [field-offset 0.3.6](https://crates.io/crates/field-offset/0.3.6) | MIT OR Apache-2.0 | [4bf96504d6e8](third-party/4bf96504d6e8.txt), [f4bc3f3c5bfd](third-party/f4bc3f3c5bfd.txt) |
| Cargo | [find-msvc-tools 0.1.14](https://crates.io/crates/find-msvc-tools/0.1.14) | MIT OR Apache-2.0 | [954f335b8baf](third-party/954f335b8baf.txt), [84e1bbfebd74](third-party/84e1bbfebd74.txt) |
| Cargo | [flate2 1.1.10](https://crates.io/crates/flate2/1.1.10) | MIT OR Apache-2.0 | [954f335b8baf](third-party/954f335b8baf.txt), [1b7402ea003f](third-party/1b7402ea003f.txt) |
| Cargo | [float-cmp 0.9.0](https://crates.io/crates/float-cmp/0.9.0) | MIT | [f0736819cfc3](third-party/f0736819cfc3.txt) |
| Cargo | [float_next_after 1.0.0](https://crates.io/crates/float_next_after/1.0.0) | MIT | [b29398da2e59](third-party/b29398da2e59.txt) |
| Cargo | [fnv 1.0.7](https://crates.io/crates/fnv/1.0.7) | Apache-2.0 / MIT | [954f335b8baf](third-party/954f335b8baf.txt), [c48b7333c00b](third-party/c48b7333c00b.txt) |
| Cargo | [foldhash 0.2.0](https://crates.io/crates/foldhash/0.2.0) | Zlib | [b1181a40b2a7](third-party/b1181a40b2a7.txt) |
| Cargo | [font-types 0.11.3](https://crates.io/crates/font-types/0.11.3) | MIT OR Apache-2.0 | [bfa7ed27d2b0](third-party/bfa7ed27d2b0.txt), [163aebd02543](third-party/163aebd02543.txt) |
| Cargo | [fontconfig-parser 0.5.9](https://crates.io/crates/fontconfig-parser/0.5.9) | MIT | [d8760bc3517a](third-party/d8760bc3517a.txt) |
| Cargo | [fontdb 0.23.0](https://crates.io/crates/fontdb/0.23.0) | MIT | [c80c671db143](third-party/c80c671db143.txt) |
| Cargo | [foreign-types 0.5.0](https://crates.io/crates/foreign-types/0.5.0) | MIT/Apache-2.0 | [6dc0e068dcf3](third-party/6dc0e068dcf3.txt), [c9067b1cc20b](third-party/c9067b1cc20b.txt) |
| Cargo | [foreign-types-macros 0.2.4](https://crates.io/crates/foreign-types-macros/0.2.4) | MIT/Apache-2.0 | [6dc0e068dcf3](third-party/6dc0e068dcf3.txt), [c9067b1cc20b](third-party/c9067b1cc20b.txt) |
| Cargo | [foreign-types-shared 0.3.1](https://crates.io/crates/foreign-types-shared/0.3.1) | MIT/Apache-2.0 | [6dc0e068dcf3](third-party/6dc0e068dcf3.txt), [c9067b1cc20b](third-party/c9067b1cc20b.txt) |
| Cargo | [form_urlencoded 1.2.3](https://crates.io/crates/form_urlencoded/1.2.3) | MIT OR Apache-2.0 | [954f335b8baf](third-party/954f335b8baf.txt), [33ed9a8ecf55](third-party/33ed9a8ecf55.txt) |
| Cargo | [fs2 0.4.3](https://crates.io/crates/fs2/0.4.3) | MIT/Apache-2.0 | [954f335b8baf](third-party/954f335b8baf.txt), [033a9383ff21](third-party/033a9383ff21.txt) |
| Cargo | [futures-channel 0.3.34](https://crates.io/crates/futures-channel/0.3.34) | MIT OR Apache-2.0 | [27480f391bd9](third-party/27480f391bd9.txt), [b420d8add23b](third-party/b420d8add23b.txt) |
| Cargo | [futures-core 0.3.34](https://crates.io/crates/futures-core/0.3.34) | MIT OR Apache-2.0 | [27480f391bd9](third-party/27480f391bd9.txt), [b420d8add23b](third-party/b420d8add23b.txt) |
| Cargo | [futures-executor 0.3.34](https://crates.io/crates/futures-executor/0.3.34) | MIT OR Apache-2.0 | [27480f391bd9](third-party/27480f391bd9.txt), [b420d8add23b](third-party/b420d8add23b.txt) |
| Cargo | [futures-io 0.3.34](https://crates.io/crates/futures-io/0.3.34) | MIT OR Apache-2.0 | [27480f391bd9](third-party/27480f391bd9.txt), [b420d8add23b](third-party/b420d8add23b.txt) |
| Cargo | [futures-lite 2.7.0](https://crates.io/crates/futures-lite/2.7.0) | Apache-2.0 OR MIT | [954f335b8baf](third-party/954f335b8baf.txt), [30fefc3a7d6a](third-party/30fefc3a7d6a.txt), [20746cc8a2fd](third-party/20746cc8a2fd.txt) |
| Cargo | [futures-macro 0.3.34](https://crates.io/crates/futures-macro/0.3.34) | MIT OR Apache-2.0 | [27480f391bd9](third-party/27480f391bd9.txt), [b420d8add23b](third-party/b420d8add23b.txt) |
| Cargo | [futures-sink 0.3.34](https://crates.io/crates/futures-sink/0.3.34) | MIT OR Apache-2.0 | [27480f391bd9](third-party/27480f391bd9.txt), [b420d8add23b](third-party/b420d8add23b.txt) |
| Cargo | [futures-task 0.3.34](https://crates.io/crates/futures-task/0.3.34) | MIT OR Apache-2.0 | [27480f391bd9](third-party/27480f391bd9.txt), [b420d8add23b](third-party/b420d8add23b.txt) |
| Cargo | [futures-util 0.3.34](https://crates.io/crates/futures-util/0.3.34) | MIT OR Apache-2.0 | [27480f391bd9](third-party/27480f391bd9.txt), [b420d8add23b](third-party/b420d8add23b.txt) |
| Cargo | [gdk 0.18.2](https://crates.io/crates/gdk/0.18.2) | MIT | [410f62c80f1b](third-party/410f62c80f1b.txt), [21a2121221d2](third-party/21a2121221d2.txt) |
| Cargo | [gdk-pixbuf 0.18.5](https://crates.io/crates/gdk-pixbuf/0.18.5) | MIT | [410f62c80f1b](third-party/410f62c80f1b.txt), [21a2121221d2](third-party/21a2121221d2.txt) |
| Cargo | [gdk-pixbuf-sys 0.18.0](https://crates.io/crates/gdk-pixbuf-sys/0.18.0) | MIT | [21a2121221d2](third-party/21a2121221d2.txt) |
| Cargo | [gdk-sys 0.18.2](https://crates.io/crates/gdk-sys/0.18.2) | MIT | [21a2121221d2](third-party/21a2121221d2.txt) |
| Cargo | [gdkwayland-sys 0.18.2](https://crates.io/crates/gdkwayland-sys/0.18.2) | MIT | [21a2121221d2](third-party/21a2121221d2.txt) |
| Cargo | [gdkx11 0.18.2](https://crates.io/crates/gdkx11/0.18.2) | MIT | [410f62c80f1b](third-party/410f62c80f1b.txt), [21a2121221d2](third-party/21a2121221d2.txt) |
| Cargo | [gdkx11-sys 0.18.2](https://crates.io/crates/gdkx11-sys/0.18.2) | MIT | [21a2121221d2](third-party/21a2121221d2.txt) |
| Cargo | [generic-array 0.14.7](https://crates.io/crates/generic-array/0.14.7) | MIT | [ad4fcfaf8d5b](third-party/ad4fcfaf8d5b.txt) |
| Cargo | [gethostname 1.1.0](https://crates.io/crates/gethostname/1.1.0) | Apache-2.0 | [954f335b8baf](third-party/954f335b8baf.txt) |
| Cargo | [getrandom 0.3.4](https://crates.io/crates/getrandom/0.3.4) | MIT OR Apache-2.0 | [e7330bf53074](third-party/e7330bf53074.txt), [73af2019a565](third-party/73af2019a565.txt) |
| Cargo | [getrandom 0.4.3](https://crates.io/crates/getrandom/0.4.3) | MIT OR Apache-2.0 | [e7330bf53074](third-party/e7330bf53074.txt), [94b1870d380c](third-party/94b1870d380c.txt) |
| Cargo | [gio 0.18.4](https://crates.io/crates/gio/0.18.4) | MIT | [410f62c80f1b](third-party/410f62c80f1b.txt), [21a2121221d2](third-party/21a2121221d2.txt) |
| Cargo | [gio-sys 0.18.1](https://crates.io/crates/gio-sys/0.18.1) | MIT | [21a2121221d2](third-party/21a2121221d2.txt) |
| Cargo | [gl_generator 0.14.0](https://crates.io/crates/gl_generator/0.14.0) | Apache-2.0 | [85ad950cce87](third-party/85ad950cce87.txt) |
| Cargo | [glib 0.18.5](https://crates.io/crates/glib/0.18.5) | MIT | [410f62c80f1b](third-party/410f62c80f1b.txt), [21a2121221d2](third-party/21a2121221d2.txt) |
| Cargo | [glib-macros 0.18.5](https://crates.io/crates/glib-macros/0.18.5) | MIT | [410f62c80f1b](third-party/410f62c80f1b.txt), [21a2121221d2](third-party/21a2121221d2.txt) |
| Cargo | [glib-sys 0.18.1](https://crates.io/crates/glib-sys/0.18.1) | MIT | [21a2121221d2](third-party/21a2121221d2.txt) |
| Cargo | [glob 0.3.4](https://crates.io/crates/glob/0.3.4) | MIT OR Apache-2.0 | [954f335b8baf](third-party/954f335b8baf.txt), [14435fbcd271](third-party/14435fbcd271.txt) |
| Cargo | [glow 0.17.0](https://crates.io/crates/glow/0.17.0) | MIT OR Apache-2.0 OR Zlib | [954f335b8baf](third-party/954f335b8baf.txt), [30fefc3a7d6a](third-party/30fefc3a7d6a.txt), [5ae1feeaf0ff](third-party/5ae1feeaf0ff.txt) |
| Cargo | [glutin_wgl_sys 0.6.1](https://crates.io/crates/glutin_wgl_sys/0.6.1) | Apache-2.0 | [1fc3bc7f4a1b](third-party/1fc3bc7f4a1b.txt) |
| Cargo | [gobject-sys 0.18.0](https://crates.io/crates/gobject-sys/0.18.0) | MIT | [21a2121221d2](third-party/21a2121221d2.txt) |
| Cargo | [gpu-allocator 0.28.0](https://crates.io/crates/gpu-allocator/0.28.0) | MIT OR Apache-2.0 | [a89aa2b64528](third-party/a89aa2b64528.txt), [ad41be6cc653](third-party/ad41be6cc653.txt) |
| Cargo | [gtk 0.18.2](https://crates.io/crates/gtk/0.18.2) | MIT | [410f62c80f1b](third-party/410f62c80f1b.txt), [21a2121221d2](third-party/21a2121221d2.txt) |
| Cargo | [gtk-sys 0.18.2](https://crates.io/crates/gtk-sys/0.18.2) | MIT | [21a2121221d2](third-party/21a2121221d2.txt) |
| Cargo | [gtk3-macros 0.18.2](https://crates.io/crates/gtk3-macros/0.18.2) | MIT | [410f62c80f1b](third-party/410f62c80f1b.txt), [21a2121221d2](third-party/21a2121221d2.txt) |
| Cargo | [half 2.7.1](https://crates.io/crates/half/2.7.1) | MIT OR Apache-2.0 | [4bf96504d6e8](third-party/4bf96504d6e8.txt), [1847e0e06981](third-party/1847e0e06981.txt) |
| Cargo | [hashbrown 0.12.3](https://crates.io/crates/hashbrown/0.12.3) | MIT OR Apache-2.0 | [954f335b8baf](third-party/954f335b8baf.txt), [ae9791f02f2b](third-party/ae9791f02f2b.txt) |
| Cargo | [hashbrown 0.14.5](https://crates.io/crates/hashbrown/0.14.5) | MIT OR Apache-2.0 | [954f335b8baf](third-party/954f335b8baf.txt), [ae9791f02f2b](third-party/ae9791f02f2b.txt) |
| Cargo | [hashbrown 0.16.1](https://crates.io/crates/hashbrown/0.16.1) | MIT OR Apache-2.0 | [954f335b8baf](third-party/954f335b8baf.txt), [ae9791f02f2b](third-party/ae9791f02f2b.txt) |
| Cargo | [hashbrown 0.17.1](https://crates.io/crates/hashbrown/0.17.1) | MIT OR Apache-2.0 | [954f335b8baf](third-party/954f335b8baf.txt), [ae9791f02f2b](third-party/ae9791f02f2b.txt) |
| Cargo | [hashlink 0.9.1](https://crates.io/crates/hashlink/0.9.1) | MIT OR Apache-2.0 | [7e1b38c60796](third-party/7e1b38c60796.txt), [e915669a595b](third-party/e915669a595b.txt) |
| Cargo | [heck 0.4.1](https://crates.io/crates/heck/0.4.1) | MIT OR Apache-2.0 | [954f335b8baf](third-party/954f335b8baf.txt), [033a9383ff21](third-party/033a9383ff21.txt) |
| Cargo | [heck 0.5.0](https://crates.io/crates/heck/0.5.0) | MIT OR Apache-2.0 | [954f335b8baf](third-party/954f335b8baf.txt), [033a9383ff21](third-party/033a9383ff21.txt) |
| Cargo | [hermit-abi 0.5.3](https://crates.io/crates/hermit-abi/0.5.3) | MIT OR Apache-2.0 | [954f335b8baf](third-party/954f335b8baf.txt), [30fefc3a7d6a](third-party/30fefc3a7d6a.txt) |
| Cargo | [hex 0.4.3](https://crates.io/crates/hex/0.4.3) | MIT OR Apache-2.0 | [6dc0e068dcf3](third-party/6dc0e068dcf3.txt), [9dde4a6ad496](third-party/9dde4a6ad496.txt) |
| Cargo | [html5ever 0.38.0](https://crates.io/crates/html5ever/0.38.0) | MIT OR Apache-2.0 | [954f335b8baf](third-party/954f335b8baf.txt), [35af0fd88338](third-party/35af0fd88338.txt) |
| Cargo | [http 1.6.0](https://crates.io/crates/http/1.6.0) | MIT OR Apache-2.0 | [881c9fe2d29b](third-party/881c9fe2d29b.txt), [f47894ff9c86](third-party/f47894ff9c86.txt) |
| Cargo | [http-body 1.1.0](https://crates.io/crates/http-body/1.1.0) | MIT | [57f841bc9767](third-party/57f841bc9767.txt) |
| Cargo | [http-body-util 0.1.5](https://crates.io/crates/http-body-util/0.1.5) | MIT | [57f841bc9767](third-party/57f841bc9767.txt) |
| Cargo | [httparse 1.10.1](https://crates.io/crates/httparse/1.10.1) | MIT OR Apache-2.0 | [954f335b8baf](third-party/954f335b8baf.txt), [8502803cebb3](third-party/8502803cebb3.txt) |
| Cargo | [httpdate 1.0.3](https://crates.io/crates/httpdate/1.0.3) | MIT OR Apache-2.0 | [793b7448f5be](third-party/793b7448f5be.txt), [8ee77b53f701](third-party/8ee77b53f701.txt) |
| Cargo | [hyper 1.13.1](https://crates.io/crates/hyper/1.13.1) | MIT | [05f344491a7d](third-party/05f344491a7d.txt) |
| Cargo | [hyper-util 0.1.21](https://crates.io/crates/hyper-util/0.1.21) | MIT | [e7d622e4783e](third-party/e7d622e4783e.txt) |
| Cargo | [iana-time-zone 0.1.65](https://crates.io/crates/iana-time-zone/0.1.65) | MIT OR Apache-2.0 | [793420c92f3c](third-party/793420c92f3c.txt), [3444712f3370](third-party/3444712f3370.txt) |
| Cargo | [iana-time-zone-haiku 0.1.2](https://crates.io/crates/iana-time-zone-haiku/0.1.2) | MIT OR Apache-2.0 | [793420c92f3c](third-party/793420c92f3c.txt), [3444712f3370](third-party/3444712f3370.txt) |
| Cargo | [ico 0.5.0](https://crates.io/crates/ico/0.5.0) | MIT | [95573f040b56](third-party/95573f040b56.txt) |
| Cargo | [icu_collections 2.1.1](https://crates.io/crates/icu_collections/2.1.1) | Unicode-3.0 | [cde87abe221f](third-party/cde87abe221f.txt) |
| Cargo | [icu_locale_core 2.1.1](https://crates.io/crates/icu_locale_core/2.1.1) | Unicode-3.0 | [cde87abe221f](third-party/cde87abe221f.txt) |
| Cargo | [icu_normalizer 2.1.1](https://crates.io/crates/icu_normalizer/2.1.1) | Unicode-3.0 | [cde87abe221f](third-party/cde87abe221f.txt) |
| Cargo | [icu_normalizer_data 2.1.1](https://crates.io/crates/icu_normalizer_data/2.1.1) | Unicode-3.0 | [cde87abe221f](third-party/cde87abe221f.txt) |
| Cargo | [icu_properties 2.1.2](https://crates.io/crates/icu_properties/2.1.2) | Unicode-3.0 | [cde87abe221f](third-party/cde87abe221f.txt) |
| Cargo | [icu_properties_data 2.1.2](https://crates.io/crates/icu_properties_data/2.1.2) | Unicode-3.0 | [cde87abe221f](third-party/cde87abe221f.txt) |
| Cargo | [icu_provider 2.1.1](https://crates.io/crates/icu_provider/2.1.1) | Unicode-3.0 | [cde87abe221f](third-party/cde87abe221f.txt) |
| Cargo | [ident_case 1.0.1](https://crates.io/crates/ident_case/1.0.1) | MIT/Apache-2.0 | [1847e0e06981](third-party/1847e0e06981.txt) |
| Cargo | [idna 1.1.0](https://crates.io/crates/idna/1.1.0) | MIT OR Apache-2.0 | [954f335b8baf](third-party/954f335b8baf.txt), [7a8093fb4a93](third-party/7a8093fb4a93.txt) |
| Cargo | [idna_adapter 1.2.1](https://crates.io/crates/idna_adapter/1.2.1) | Apache-2.0 OR MIT | [954f335b8baf](third-party/954f335b8baf.txt), [0d8a0aecbcba](third-party/0d8a0aecbcba.txt) |
| Cargo | [imagesize 0.13.0](https://crates.io/crates/imagesize/0.13.0) | MIT | [46404bc95dfc](third-party/46404bc95dfc.txt) |
| Cargo | [indexmap 1.9.3](https://crates.io/crates/indexmap/1.9.3) | Apache-2.0 OR MIT | [954f335b8baf](third-party/954f335b8baf.txt), [4f2ac128e429](third-party/4f2ac128e429.txt) |
| Cargo | [indexmap 2.14.2](https://crates.io/crates/indexmap/2.14.2) | Apache-2.0 OR MIT | [954f335b8baf](third-party/954f335b8baf.txt), [4f2ac128e429](third-party/4f2ac128e429.txt) |
| Cargo | [infer 0.19.0](https://crates.io/crates/infer/0.19.0) | MIT | [7804ded9273b](third-party/7804ded9273b.txt) |
| Cargo | [ipnet 2.12.3](https://crates.io/crates/ipnet/2.12.3) | MIT OR Apache-2.0 | [9d8e882729a5](third-party/9d8e882729a5.txt), [c935506fff2e](third-party/c935506fff2e.txt) |
| Cargo | [is_terminal_polyfill 1.70.2](https://crates.io/crates/is_terminal_polyfill/1.70.2) | MIT OR Apache-2.0 | [6dc0e068dcf3](third-party/6dc0e068dcf3.txt), [4498464c2864](third-party/4498464c2864.txt) |
| Cargo | [itoa 1.0.18](https://crates.io/crates/itoa/1.0.18) | MIT OR Apache-2.0 | [85ad950cce87](third-party/85ad950cce87.txt), [30fefc3a7d6a](third-party/30fefc3a7d6a.txt) |
| Cargo | [javascriptcore-rs 1.1.2](https://crates.io/crates/javascriptcore-rs/1.1.2) | MIT | [8a08757a7c38](third-party/8a08757a7c38.txt) |
| Cargo | [javascriptcore-rs-sys 1.1.1](https://crates.io/crates/javascriptcore-rs-sys/1.1.1) | MIT | [4603441e4a5a](third-party/4603441e4a5a.txt) |
| Cargo | [jni 0.21.1](https://crates.io/crates/jni/0.21.1) | MIT/Apache-2.0 | [954f335b8baf](third-party/954f335b8baf.txt), [6c1dcd86d8ae](third-party/6c1dcd86d8ae.txt) |
| Cargo | [jni 0.22.4](https://crates.io/crates/jni/0.22.4) | MIT OR Apache-2.0 | [85ad950cce87](third-party/85ad950cce87.txt) |
| Cargo | [jni-macros 0.22.4](https://crates.io/crates/jni-macros/0.22.4) | MIT OR Apache-2.0 | [85ad950cce87](third-party/85ad950cce87.txt) |
| Cargo | [jni-sys 0.3.1](https://crates.io/crates/jni-sys/0.3.1) | MIT OR Apache-2.0 | [6dc0e068dcf3](third-party/6dc0e068dcf3.txt), [3a771adcf280](third-party/3a771adcf280.txt) |
| Cargo | [jni-sys 0.4.1](https://crates.io/crates/jni-sys/0.4.1) | MIT OR Apache-2.0 | [6dc0e068dcf3](third-party/6dc0e068dcf3.txt), [3a771adcf280](third-party/3a771adcf280.txt) |
| Cargo | [jni-sys-macros 0.4.1](https://crates.io/crates/jni-sys-macros/0.4.1) | MIT OR Apache-2.0 | [85ad950cce87](third-party/85ad950cce87.txt) |
| Cargo | [jobserver 0.1.35](https://crates.io/crates/jobserver/0.1.35) | MIT OR Apache-2.0 | [954f335b8baf](third-party/954f335b8baf.txt), [84e1bbfebd74](third-party/84e1bbfebd74.txt) |
| Cargo | [js-sys 0.3.106](https://crates.io/crates/js-sys/0.3.106) | MIT OR Apache-2.0 | [954f335b8baf](third-party/954f335b8baf.txt), [84e1bbfebd74](third-party/84e1bbfebd74.txt) |
| Cargo | [json-patch 3.0.1](https://crates.io/crates/json-patch/3.0.1) | MIT/Apache-2.0 | [6dc0e068dcf3](third-party/6dc0e068dcf3.txt), [19328c46c44f](third-party/19328c46c44f.txt) |
| Cargo | [jsonptr 0.6.3](https://crates.io/crates/jsonptr/0.6.3) | MIT OR Apache-2.0 | [5f89ce4ac63b](third-party/5f89ce4ac63b.txt), [055a17110636](third-party/055a17110636.txt) |
| Cargo | [keyboard-types 0.7.0](https://crates.io/crates/keyboard-types/0.7.0) | MIT OR Apache-2.0 | [954f335b8baf](third-party/954f335b8baf.txt), [31dbbab009f1](third-party/31dbbab009f1.txt) |
| Cargo | [khronos-egl 6.0.0](https://crates.io/crates/khronos-egl/6.0.0) | MIT/Apache-2.0 | [954f335b8baf](third-party/954f335b8baf.txt), [30fefc3a7d6a](third-party/30fefc3a7d6a.txt) |
| Cargo | [khronos_api 3.1.0](https://crates.io/crates/khronos_api/3.1.0) | Apache-2.0 | [85ad950cce87](third-party/85ad950cce87.txt) |
| Cargo | [kurbo 0.11.3](https://crates.io/crates/kurbo/0.11.3) | Apache-2.0 OR MIT | [283ea6cc2997](third-party/283ea6cc2997.txt), [0e297345cbd9](third-party/0e297345cbd9.txt) |
| Cargo | [kurbo 0.13.1](https://crates.io/crates/kurbo/0.13.1) | Apache-2.0 OR MIT | [283ea6cc2997](third-party/283ea6cc2997.txt), [0e297345cbd9](third-party/0e297345cbd9.txt) |
| Cargo | [libappindicator 0.9.0](https://crates.io/crates/libappindicator/0.9.0) | Apache-2.0 OR MIT | [954f335b8baf](third-party/954f335b8baf.txt), [d2c4a2667e88](third-party/d2c4a2667e88.txt) |
| Cargo | [libappindicator-sys 0.9.0](https://crates.io/crates/libappindicator-sys/0.9.0) | Apache-2.0 OR MIT | [85ad950cce87](third-party/85ad950cce87.txt) |
| Cargo | [libc 0.2.191](https://crates.io/crates/libc/0.2.191) | MIT OR Apache-2.0 | [85ad950cce87](third-party/85ad950cce87.txt), [c96302294382](third-party/c96302294382.txt) |
| Cargo | [libdbus-sys 0.2.7](https://crates.io/crates/libdbus-sys/0.2.7) | Apache-2.0/MIT | [8d2ca3a111ce](third-party/8d2ca3a111ce.txt), [de3911c2d98c](third-party/de3911c2d98c.txt) |
| Cargo | [libloading 0.7.4](https://crates.io/crates/libloading/0.7.4) | ISC | [bbf1ea3140c4](third-party/bbf1ea3140c4.txt) |
| Cargo | [libloading 0.8.9](https://crates.io/crates/libloading/0.8.9) | ISC | [bbf1ea3140c4](third-party/bbf1ea3140c4.txt) |
| Cargo | [libm 0.2.16](https://crates.io/crates/libm/0.2.16) | MIT | [5f5535fee8ec](third-party/5f5535fee8ec.txt) |
| Cargo | [libredox 0.1.25](https://crates.io/crates/libredox/0.1.25) | MIT | [7dbbefcddfaa](third-party/7dbbefcddfaa.txt) |
| Cargo | [libsqlite3-sys 0.30.1](https://crates.io/crates/libsqlite3-sys/0.30.1) | MIT | [1b22c7467645](third-party/1b22c7467645.txt) |
| Cargo | [linux-raw-sys 0.12.1](https://crates.io/crates/linux-raw-sys/0.12.1) | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | [7813bacdaa2b](third-party/7813bacdaa2b.txt), [954f335b8baf](third-party/954f335b8baf.txt), [2f213ec6b135](third-party/2f213ec6b135.txt), [30fefc3a7d6a](third-party/30fefc3a7d6a.txt) |
| Cargo | [linux-raw-sys 0.4.15](https://crates.io/crates/linux-raw-sys/0.4.15) | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | [7813bacdaa2b](third-party/7813bacdaa2b.txt), [954f335b8baf](third-party/954f335b8baf.txt), [2f213ec6b135](third-party/2f213ec6b135.txt), [30fefc3a7d6a](third-party/30fefc3a7d6a.txt) |
| Cargo | [litemap 0.8.3](https://crates.io/crates/litemap/0.8.3) | Unicode-3.0 | [cde87abe221f](third-party/cde87abe221f.txt) |
| Cargo | [litrs 1.0.1](https://crates.io/crates/litrs/1.0.1) | MIT OR Apache-2.0 | [85ad950cce87](third-party/85ad950cce87.txt), [da6604db16c0](third-party/da6604db16c0.txt) |
| Cargo | [lock_api 0.4.14](https://crates.io/crates/lock_api/0.4.14) | MIT OR Apache-2.0 | [954f335b8baf](third-party/954f335b8baf.txt), [8d1f81ea4e87](third-party/8d1f81ea4e87.txt) |
| Cargo | [log 0.4.34](https://crates.io/crates/log/0.4.34) | MIT OR Apache-2.0 | [954f335b8baf](third-party/954f335b8baf.txt), [14435fbcd271](third-party/14435fbcd271.txt) |
| Cargo | [lyon 1.0.19](https://crates.io/crates/lyon/1.0.19) | MIT OR Apache-2.0 | [85ad950cce87](third-party/85ad950cce87.txt) |
| Cargo | [lyon_algorithms 1.0.21](https://crates.io/crates/lyon_algorithms/1.0.21) | MIT OR Apache-2.0 | [85ad950cce87](third-party/85ad950cce87.txt) |
| Cargo | [lyon_geom 1.0.19](https://crates.io/crates/lyon_geom/1.0.19) | MIT OR Apache-2.0 | [85ad950cce87](third-party/85ad950cce87.txt) |
| Cargo | [lyon_path 1.0.19](https://crates.io/crates/lyon_path/1.0.19) | MIT OR Apache-2.0 | [85ad950cce87](third-party/85ad950cce87.txt) |
| Cargo | [lyon_tessellation 1.0.22](https://crates.io/crates/lyon_tessellation/1.0.22) | MIT OR Apache-2.0 | [85ad950cce87](third-party/85ad950cce87.txt) |
| Cargo | [markup5ever 0.38.0](https://crates.io/crates/markup5ever/0.38.0) | MIT OR Apache-2.0 | [954f335b8baf](third-party/954f335b8baf.txt), [35af0fd88338](third-party/35af0fd88338.txt) |
| Cargo | [memchr 2.8.3](https://crates.io/crates/memchr/2.8.3) | Unlicense OR MIT | [65314a6c9668](third-party/65314a6c9668.txt), [154c1af2b38e](third-party/154c1af2b38e.txt), [ca2abdf69588](third-party/ca2abdf69588.txt) |
| Cargo | [memmap2 0.9.11](https://crates.io/crates/memmap2/0.9.11) | MIT OR Apache-2.0 | [b733dbc79d3d](third-party/b733dbc79d3d.txt), [c18ee669bac9](third-party/c18ee669bac9.txt) |
| Cargo | [memoffset 0.9.1](https://crates.io/crates/memoffset/0.9.1) | MIT | [3234ac558162](third-party/3234ac558162.txt) |
| Cargo | [mime 0.3.18](https://crates.io/crates/mime/0.3.18) | MIT OR Apache-2.0 | [954f335b8baf](third-party/954f335b8baf.txt), [a302dc760d97](third-party/a302dc760d97.txt) |
| Cargo | [miniz_oxide 0.8.9](https://crates.io/crates/miniz_oxide/0.8.9) | MIT OR Zlib OR Apache-2.0 | [7427abc63036](third-party/7427abc63036.txt), [4bf96504d6e8](third-party/4bf96504d6e8.txt), [ac9859ce4e9a](third-party/ac9859ce4e9a.txt), [eac3911cc3d4](third-party/eac3911cc3d4.txt) |
| Cargo | [miniz_oxide 0.9.1](https://crates.io/crates/miniz_oxide/0.9.1) | MIT OR Zlib OR Apache-2.0 | [7427abc63036](third-party/7427abc63036.txt), [4bf96504d6e8](third-party/4bf96504d6e8.txt), [ac9859ce4e9a](third-party/ac9859ce4e9a.txt), [eac3911cc3d4](third-party/eac3911cc3d4.txt) |
| Cargo | [mio 1.2.5](https://crates.io/crates/mio/1.2.5) | MIT | [c804065b0956](third-party/c804065b0956.txt) |
| Cargo | [muda 0.19.3](https://crates.io/crates/muda/0.19.3) | Apache-2.0 OR MIT | [954f335b8baf](third-party/954f335b8baf.txt), [859a90323b68](third-party/859a90323b68.txt), [b99f9d43803f](third-party/b99f9d43803f.txt) |
| Cargo | [naga 30.0.1](https://crates.io/crates/naga/30.0.1) | MIT OR Apache-2.0 | [4bf96504d6e8](third-party/4bf96504d6e8.txt), [359c5310b394](third-party/359c5310b394.txt) |
| Cargo | [naga-types 30.0.1](https://crates.io/crates/naga-types/30.0.1) | MIT OR Apache-2.0 | [4bf96504d6e8](third-party/4bf96504d6e8.txt), [359c5310b394](third-party/359c5310b394.txt) |
| Cargo | [ndk 0.9.0](https://crates.io/crates/ndk/0.9.0) | MIT OR Apache-2.0 | [85ad950cce87](third-party/85ad950cce87.txt) |
| Cargo | [ndk-context 0.1.1](https://crates.io/crates/ndk-context/0.1.1) | MIT OR Apache-2.0 | [85ad950cce87](third-party/85ad950cce87.txt) |
| Cargo | [ndk-sys 0.6.0+11769913](https://crates.io/crates/ndk-sys/0.6.0+11769913) | MIT OR Apache-2.0 | [85ad950cce87](third-party/85ad950cce87.txt) |
| Cargo | [new_debug_unreachable 1.0.6](https://crates.io/crates/new_debug_unreachable/1.0.6) | MIT | [42d8a095dbff](third-party/42d8a095dbff.txt) |
| Cargo | [num-bigint 0.4.8](https://crates.io/crates/num-bigint/0.4.8) | MIT OR Apache-2.0 | [954f335b8baf](third-party/954f335b8baf.txt), [14435fbcd271](third-party/14435fbcd271.txt) |
| Cargo | [num-conv 0.1.0](https://crates.io/crates/num-conv/0.1.0) | MIT OR Apache-2.0 | [35660f0f1f5a](third-party/35660f0f1f5a.txt), [d79406a9ad24](third-party/d79406a9ad24.txt) |
| Cargo | [num-integer 0.1.47](https://crates.io/crates/num-integer/0.1.47) | MIT OR Apache-2.0 | [954f335b8baf](third-party/954f335b8baf.txt), [14435fbcd271](third-party/14435fbcd271.txt) |
| Cargo | [num-traits 0.2.19](https://crates.io/crates/num-traits/0.2.19) | MIT OR Apache-2.0 | [954f335b8baf](third-party/954f335b8baf.txt), [14435fbcd271](third-party/14435fbcd271.txt) |
| Cargo | [num_enum 0.7.6](https://crates.io/crates/num_enum/0.7.6) | BSD-3-Clause OR MIT OR Apache-2.0 | [85ad950cce87](third-party/85ad950cce87.txt), [882b129495bc](third-party/882b129495bc.txt), [30fefc3a7d6a](third-party/30fefc3a7d6a.txt) |
| Cargo | [num_enum_derive 0.7.6](https://crates.io/crates/num_enum_derive/0.7.6) | BSD-3-Clause OR MIT OR Apache-2.0 | [85ad950cce87](third-party/85ad950cce87.txt), [882b129495bc](third-party/882b129495bc.txt), [30fefc3a7d6a](third-party/30fefc3a7d6a.txt) |
| Cargo | [objc-sys 0.3.5](https://crates.io/crates/objc-sys/0.3.5) | MIT | [20712cc56fa0](third-party/20712cc56fa0.txt) |
| Cargo | [objc2 0.5.3](https://crates.io/crates/objc2/0.5.3) | MIT | [20712cc56fa0](third-party/20712cc56fa0.txt) |
| Cargo | [objc2 0.6.5](https://crates.io/crates/objc2/0.6.5) | MIT | [20712cc56fa0](third-party/20712cc56fa0.txt), [1aa0a3422448](third-party/1aa0a3422448.txt) |
| Cargo | [objc2-app-kit 0.2.2](https://crates.io/crates/objc2-app-kit/0.2.2) | MIT | [20712cc56fa0](third-party/20712cc56fa0.txt) |
| Cargo | [objc2-app-kit 0.3.2](https://crates.io/crates/objc2-app-kit/0.3.2) | Zlib OR Apache-2.0 OR MIT | [20712cc56fa0](third-party/20712cc56fa0.txt), [1aa0a3422448](third-party/1aa0a3422448.txt) |
| Cargo | [objc2-cloud-kit 0.2.2](https://crates.io/crates/objc2-cloud-kit/0.2.2) | MIT | [20712cc56fa0](third-party/20712cc56fa0.txt) |
| Cargo | [objc2-cloud-kit 0.3.2](https://crates.io/crates/objc2-cloud-kit/0.3.2) | Zlib OR Apache-2.0 OR MIT | [20712cc56fa0](third-party/20712cc56fa0.txt), [1aa0a3422448](third-party/1aa0a3422448.txt) |
| Cargo | [objc2-contacts 0.2.2](https://crates.io/crates/objc2-contacts/0.2.2) | MIT | [20712cc56fa0](third-party/20712cc56fa0.txt) |
| Cargo | [objc2-core-data 0.2.2](https://crates.io/crates/objc2-core-data/0.2.2) | MIT | [20712cc56fa0](third-party/20712cc56fa0.txt) |
| Cargo | [objc2-core-data 0.3.2](https://crates.io/crates/objc2-core-data/0.3.2) | Zlib OR Apache-2.0 OR MIT | [20712cc56fa0](third-party/20712cc56fa0.txt), [1aa0a3422448](third-party/1aa0a3422448.txt) |
| Cargo | [objc2-core-foundation 0.3.2](https://crates.io/crates/objc2-core-foundation/0.3.2) | Zlib OR Apache-2.0 OR MIT | [20712cc56fa0](third-party/20712cc56fa0.txt), [1aa0a3422448](third-party/1aa0a3422448.txt) |
| Cargo | [objc2-core-graphics 0.3.2](https://crates.io/crates/objc2-core-graphics/0.3.2) | Zlib OR Apache-2.0 OR MIT | [20712cc56fa0](third-party/20712cc56fa0.txt), [1aa0a3422448](third-party/1aa0a3422448.txt) |
| Cargo | [objc2-core-image 0.2.2](https://crates.io/crates/objc2-core-image/0.2.2) | MIT | [20712cc56fa0](third-party/20712cc56fa0.txt) |
| Cargo | [objc2-core-image 0.3.2](https://crates.io/crates/objc2-core-image/0.3.2) | Zlib OR Apache-2.0 OR MIT | [20712cc56fa0](third-party/20712cc56fa0.txt), [1aa0a3422448](third-party/1aa0a3422448.txt) |
| Cargo | [objc2-core-location 0.2.2](https://crates.io/crates/objc2-core-location/0.2.2) | MIT | [20712cc56fa0](third-party/20712cc56fa0.txt) |
| Cargo | [objc2-core-location 0.3.2](https://crates.io/crates/objc2-core-location/0.3.2) | Zlib OR Apache-2.0 OR MIT | [20712cc56fa0](third-party/20712cc56fa0.txt), [1aa0a3422448](third-party/1aa0a3422448.txt) |
| Cargo | [objc2-core-text 0.3.2](https://crates.io/crates/objc2-core-text/0.3.2) | Zlib OR Apache-2.0 OR MIT | [20712cc56fa0](third-party/20712cc56fa0.txt), [1aa0a3422448](third-party/1aa0a3422448.txt) |
| Cargo | [objc2-encode 4.1.0](https://crates.io/crates/objc2-encode/4.1.0) | MIT | [20712cc56fa0](third-party/20712cc56fa0.txt), [1aa0a3422448](third-party/1aa0a3422448.txt) |
| Cargo | [objc2-exception-helper 0.1.1](https://crates.io/crates/objc2-exception-helper/0.1.1) | Zlib OR Apache-2.0 OR MIT | [20712cc56fa0](third-party/20712cc56fa0.txt), [1aa0a3422448](third-party/1aa0a3422448.txt) |
| Cargo | [objc2-foundation 0.2.2](https://crates.io/crates/objc2-foundation/0.2.2) | MIT | [20712cc56fa0](third-party/20712cc56fa0.txt) |
| Cargo | [objc2-foundation 0.3.2](https://crates.io/crates/objc2-foundation/0.3.2) | MIT | [20712cc56fa0](third-party/20712cc56fa0.txt), [1aa0a3422448](third-party/1aa0a3422448.txt) |
| Cargo | [objc2-io-surface 0.3.2](https://crates.io/crates/objc2-io-surface/0.3.2) | Zlib OR Apache-2.0 OR MIT | [20712cc56fa0](third-party/20712cc56fa0.txt), [1aa0a3422448](third-party/1aa0a3422448.txt) |
| Cargo | [objc2-link-presentation 0.2.2](https://crates.io/crates/objc2-link-presentation/0.2.2) | MIT | [20712cc56fa0](third-party/20712cc56fa0.txt) |
| Cargo | [objc2-metal 0.2.2](https://crates.io/crates/objc2-metal/0.2.2) | MIT | [20712cc56fa0](third-party/20712cc56fa0.txt) |
| Cargo | [objc2-metal 0.3.2](https://crates.io/crates/objc2-metal/0.3.2) | Zlib OR Apache-2.0 OR MIT | [20712cc56fa0](third-party/20712cc56fa0.txt), [1aa0a3422448](third-party/1aa0a3422448.txt) |
| Cargo | [objc2-quartz-core 0.2.2](https://crates.io/crates/objc2-quartz-core/0.2.2) | MIT | [20712cc56fa0](third-party/20712cc56fa0.txt) |
| Cargo | [objc2-quartz-core 0.3.2](https://crates.io/crates/objc2-quartz-core/0.3.2) | Zlib OR Apache-2.0 OR MIT | [20712cc56fa0](third-party/20712cc56fa0.txt), [1aa0a3422448](third-party/1aa0a3422448.txt) |
| Cargo | [objc2-symbols 0.2.2](https://crates.io/crates/objc2-symbols/0.2.2) | MIT | [20712cc56fa0](third-party/20712cc56fa0.txt) |
| Cargo | [objc2-ui-kit 0.2.2](https://crates.io/crates/objc2-ui-kit/0.2.2) | MIT | [20712cc56fa0](third-party/20712cc56fa0.txt) |
| Cargo | [objc2-ui-kit 0.3.2](https://crates.io/crates/objc2-ui-kit/0.3.2) | Zlib OR Apache-2.0 OR MIT | [20712cc56fa0](third-party/20712cc56fa0.txt), [1aa0a3422448](third-party/1aa0a3422448.txt) |
| Cargo | [objc2-uniform-type-identifiers 0.2.2](https://crates.io/crates/objc2-uniform-type-identifiers/0.2.2) | MIT | [20712cc56fa0](third-party/20712cc56fa0.txt) |
| Cargo | [objc2-user-notifications 0.2.2](https://crates.io/crates/objc2-user-notifications/0.2.2) | MIT | [20712cc56fa0](third-party/20712cc56fa0.txt) |
| Cargo | [objc2-user-notifications 0.3.2](https://crates.io/crates/objc2-user-notifications/0.3.2) | Zlib OR Apache-2.0 OR MIT | [20712cc56fa0](third-party/20712cc56fa0.txt), [1aa0a3422448](third-party/1aa0a3422448.txt) |
| Cargo | [objc2-web-kit 0.3.2](https://crates.io/crates/objc2-web-kit/0.3.2) | Zlib OR Apache-2.0 OR MIT | [20712cc56fa0](third-party/20712cc56fa0.txt), [1aa0a3422448](third-party/1aa0a3422448.txt) |
| Cargo | [once_cell 1.21.4](https://crates.io/crates/once_cell/1.21.4) | MIT OR Apache-2.0 | [954f335b8baf](third-party/954f335b8baf.txt), [30fefc3a7d6a](third-party/30fefc3a7d6a.txt) |
| Cargo | [once_cell_polyfill 1.70.2](https://crates.io/crates/once_cell_polyfill/1.70.2) | MIT OR Apache-2.0 | [6dc0e068dcf3](third-party/6dc0e068dcf3.txt), [4498464c2864](third-party/4498464c2864.txt) |
| Cargo | [option-ext 0.2.0](https://crates.io/crates/option-ext/0.2.0) | MPL-2.0 | [fb72181dd024](third-party/fb72181dd024.txt) |
| Cargo | [orbclient 0.3.55](https://crates.io/crates/orbclient/0.3.55) | MIT | [ba096b9958e5](third-party/ba096b9958e5.txt) |
| Cargo | [ordered-float 5.4.0](https://crates.io/crates/ordered-float/5.4.0) | MIT | [42d8a095dbff](third-party/42d8a095dbff.txt) |
| Cargo | [ordered-stream 0.2.0](https://crates.io/crates/ordered-stream/0.2.0) | MIT OR Apache-2.0 | [954f335b8baf](third-party/954f335b8baf.txt), [30fefc3a7d6a](third-party/30fefc3a7d6a.txt) |
| Cargo | [owned_ttf_parser 0.25.1](https://crates.io/crates/owned_ttf_parser/0.25.1) | Apache-2.0 | [4bf96504d6e8](third-party/4bf96504d6e8.txt) |
| Cargo | [pango 0.18.3](https://crates.io/crates/pango/0.18.3) | MIT | [410f62c80f1b](third-party/410f62c80f1b.txt), [21a2121221d2](third-party/21a2121221d2.txt) |
| Cargo | [pango-sys 0.18.0](https://crates.io/crates/pango-sys/0.18.0) | MIT | [21a2121221d2](third-party/21a2121221d2.txt) |
| Cargo | [parking 2.2.1](https://crates.io/crates/parking/2.2.1) | Apache-2.0 OR MIT | [954f335b8baf](third-party/954f335b8baf.txt), [30fefc3a7d6a](third-party/30fefc3a7d6a.txt), [c43e20176655](third-party/c43e20176655.txt) |
| Cargo | [parking_lot 0.12.5](https://crates.io/crates/parking_lot/0.12.5) | MIT OR Apache-2.0 | [954f335b8baf](third-party/954f335b8baf.txt), [8d1f81ea4e87](third-party/8d1f81ea4e87.txt) |
| Cargo | [parking_lot_core 0.9.12](https://crates.io/crates/parking_lot_core/0.9.12) | MIT OR Apache-2.0 | [954f335b8baf](third-party/954f335b8baf.txt), [8d1f81ea4e87](third-party/8d1f81ea4e87.txt) |
| Cargo | [pdf-writer 0.12.1](https://crates.io/crates/pdf-writer/0.12.1) | MIT OR Apache-2.0 | [85ad950cce87](third-party/85ad950cce87.txt), [1847e0e06981](third-party/1847e0e06981.txt) |
| Cargo | [percent-encoding 2.3.2](https://crates.io/crates/percent-encoding/2.3.2) | MIT OR Apache-2.0 | [954f335b8baf](third-party/954f335b8baf.txt), [7a8093fb4a93](third-party/7a8093fb4a93.txt) |
| Cargo | [phf 0.13.1](https://crates.io/crates/phf/0.13.1) | MIT | [ec5d7c323662](third-party/ec5d7c323662.txt) |
| Cargo | [phf_codegen 0.13.1](https://crates.io/crates/phf_codegen/0.13.1) | MIT | [ec5d7c323662](third-party/ec5d7c323662.txt) |
| Cargo | [phf_generator 0.13.1](https://crates.io/crates/phf_generator/0.13.1) | MIT | [ec5d7c323662](third-party/ec5d7c323662.txt) |
| Cargo | [phf_macros 0.13.1](https://crates.io/crates/phf_macros/0.13.1) | MIT | [ec5d7c323662](third-party/ec5d7c323662.txt) |
| Cargo | [phf_shared 0.13.1](https://crates.io/crates/phf_shared/0.13.1) | MIT | [ec5d7c323662](third-party/ec5d7c323662.txt) |
| Cargo | [pico-args 0.5.0](https://crates.io/crates/pico-args/0.5.0) | MIT | [426cb3e489bc](third-party/426cb3e489bc.txt) |
| Cargo | [pin-project 1.1.13](https://crates.io/crates/pin-project/1.1.13) | Apache-2.0 OR MIT | [4bf96504d6e8](third-party/4bf96504d6e8.txt), [30fefc3a7d6a](third-party/30fefc3a7d6a.txt) |
| Cargo | [pin-project-internal 1.1.13](https://crates.io/crates/pin-project-internal/1.1.13) | Apache-2.0 OR MIT | [4bf96504d6e8](third-party/4bf96504d6e8.txt), [30fefc3a7d6a](third-party/30fefc3a7d6a.txt) |
| Cargo | [pin-project-lite 0.2.17](https://crates.io/crates/pin-project-lite/0.2.17) | Apache-2.0 OR MIT | [4bf96504d6e8](third-party/4bf96504d6e8.txt), [30fefc3a7d6a](third-party/30fefc3a7d6a.txt) |
| Cargo | [piper 0.2.5](https://crates.io/crates/piper/0.2.5) | MIT OR Apache-2.0 | [954f335b8baf](third-party/954f335b8baf.txt), [30fefc3a7d6a](third-party/30fefc3a7d6a.txt) |
| Cargo | [pkg-config 0.3.34](https://crates.io/crates/pkg-config/0.3.34) | MIT OR Apache-2.0 | [954f335b8baf](third-party/954f335b8baf.txt), [84e1bbfebd74](third-party/84e1bbfebd74.txt) |
| Cargo | [plain 0.2.3](https://crates.io/crates/plain/0.2.3) | MIT/Apache-2.0 | [954f335b8baf](third-party/954f335b8baf.txt), [077bcad73a0b](third-party/077bcad73a0b.txt) |
| Cargo | [plist 1.8.0](https://crates.io/crates/plist/1.8.0) | MIT | [5b0ae40d1a35](third-party/5b0ae40d1a35.txt) |
| Cargo | [png 0.17.16](https://crates.io/crates/png/0.17.16) | MIT OR Apache-2.0 | [954f335b8baf](third-party/954f335b8baf.txt), [80cdd90699e4](third-party/80cdd90699e4.txt) |
| Cargo | [png 0.18.1](https://crates.io/crates/png/0.18.1) | MIT OR Apache-2.0 | [954f335b8baf](third-party/954f335b8baf.txt), [80cdd90699e4](third-party/80cdd90699e4.txt) |
| Cargo | [polling 3.11.0](https://crates.io/crates/polling/3.11.0) | Apache-2.0 OR MIT | [954f335b8baf](third-party/954f335b8baf.txt), [30fefc3a7d6a](third-party/30fefc3a7d6a.txt) |
| Cargo | [pollster 0.4.0](https://crates.io/crates/pollster/0.4.0) | Apache-2.0/MIT | [954f335b8baf](third-party/954f335b8baf.txt), [d495abbfe409](third-party/d495abbfe409.txt) |
| Cargo | [polycool 0.4.0](https://crates.io/crates/polycool/0.4.0) | MIT OR Apache-2.0 | [283ea6cc2997](third-party/283ea6cc2997.txt), [0e297345cbd9](third-party/0e297345cbd9.txt) |
| Cargo | [portable-atomic 1.15.0](https://crates.io/crates/portable-atomic/1.15.0) | Apache-2.0 OR MIT | [4bf96504d6e8](third-party/4bf96504d6e8.txt), [30fefc3a7d6a](third-party/30fefc3a7d6a.txt) |
| Cargo | [portable-atomic-util 0.2.8](https://crates.io/crates/portable-atomic-util/0.2.8) | Apache-2.0 OR MIT | [4bf96504d6e8](third-party/4bf96504d6e8.txt), [30fefc3a7d6a](third-party/30fefc3a7d6a.txt) |
| Cargo | [potential_utf 0.1.6](https://crates.io/crates/potential_utf/0.1.6) | Unicode-3.0 | [cde87abe221f](third-party/cde87abe221f.txt) |
| Cargo | [powerfmt 0.2.1](https://crates.io/crates/powerfmt/0.2.1) | MIT OR Apache-2.0 | [4b05c4b43039](third-party/4b05c4b43039.txt), [6e972f314e81](third-party/6e972f314e81.txt) |
| Cargo | [ppv-lite86 0.2.21](https://crates.io/crates/ppv-lite86/0.2.21) | MIT OR Apache-2.0 | [f0a559a11420](third-party/f0a559a11420.txt), [b2a541f10560](third-party/b2a541f10560.txt) |
| Cargo | [precomputed-hash 0.1.1](https://crates.io/crates/precomputed-hash/0.1.1) | MIT | [695de7436b47](third-party/695de7436b47.txt) |
| Cargo | [presser 0.3.1](https://crates.io/crates/presser/0.3.1) | MIT OR Apache-2.0 | [7e1b38c60796](third-party/7e1b38c60796.txt), [6d182023b788](third-party/6d182023b788.txt) |
| Cargo | [proc-macro-crate 1.3.1](https://crates.io/crates/proc-macro-crate/1.3.1) | MIT OR Apache-2.0 | [1bc86297d032](third-party/1bc86297d032.txt), [30fefc3a7d6a](third-party/30fefc3a7d6a.txt) |
| Cargo | [proc-macro-crate 2.0.2](https://crates.io/crates/proc-macro-crate/2.0.2) | MIT OR Apache-2.0 | [1bc86297d032](third-party/1bc86297d032.txt), [30fefc3a7d6a](third-party/30fefc3a7d6a.txt) |
| Cargo | [proc-macro-crate 3.5.0](https://crates.io/crates/proc-macro-crate/3.5.0) | MIT OR Apache-2.0 | [1bc86297d032](third-party/1bc86297d032.txt), [30fefc3a7d6a](third-party/30fefc3a7d6a.txt) |
| Cargo | [proc-macro-error 1.0.4](https://crates.io/crates/proc-macro-error/1.0.4) | MIT OR Apache-2.0 | [2bbedf556bfd](third-party/2bbedf556bfd.txt), [c7495b7b3a52](third-party/c7495b7b3a52.txt) |
| Cargo | [proc-macro-error-attr 1.0.4](https://crates.io/crates/proc-macro-error-attr/1.0.4) | MIT OR Apache-2.0 | [2bbedf556bfd](third-party/2bbedf556bfd.txt), [c7495b7b3a52](third-party/c7495b7b3a52.txt) |
| Cargo | [proc-macro2 1.0.107](https://crates.io/crates/proc-macro2/1.0.107) | MIT OR Apache-2.0 | [85ad950cce87](third-party/85ad950cce87.txt), [30fefc3a7d6a](third-party/30fefc3a7d6a.txt) |
| Cargo | [profiling 1.0.18](https://crates.io/crates/profiling/1.0.18) | MIT OR Apache-2.0 | [85ad950cce87](third-party/85ad950cce87.txt) |
| Cargo | [quick-xml 0.38.4](https://crates.io/crates/quick-xml/0.38.4) | MIT | [12bfa73c9eac](third-party/12bfa73c9eac.txt) |
| Cargo | [quick-xml 0.41.0](https://crates.io/crates/quick-xml/0.41.0) | MIT | [12bfa73c9eac](third-party/12bfa73c9eac.txt) |
| Cargo | [quote 1.0.47](https://crates.io/crates/quote/1.0.47) | MIT OR Apache-2.0 | [85ad950cce87](third-party/85ad950cce87.txt), [30fefc3a7d6a](third-party/30fefc3a7d6a.txt) |
| Cargo | [r-efi 5.3.0](https://crates.io/crates/r-efi/5.3.0) | MIT OR Apache-2.0 OR LGPL-2.1-or-later | [85ad950cce87](third-party/85ad950cce87.txt) |
| Cargo | [r-efi 6.0.0](https://crates.io/crates/r-efi/6.0.0) | MIT OR Apache-2.0 OR LGPL-2.1-or-later | [85ad950cce87](third-party/85ad950cce87.txt) |
| Cargo | [rand 0.9.5](https://crates.io/crates/rand/0.9.5) | MIT OR Apache-2.0 | [2411d70acb18](third-party/2411d70acb18.txt), [fee4d7ce394c](third-party/fee4d7ce394c.txt), [cc367a7134c2](third-party/cc367a7134c2.txt) |
| Cargo | [rand_chacha 0.9.0](https://crates.io/crates/rand_chacha/0.9.0) | MIT OR Apache-2.0 | [2411d70acb18](third-party/2411d70acb18.txt), [fee4d7ce394c](third-party/fee4d7ce394c.txt), [cc367a7134c2](third-party/cc367a7134c2.txt) |
| Cargo | [rand_core 0.9.5](https://crates.io/crates/rand_core/0.9.5) | MIT OR Apache-2.0 | [2411d70acb18](third-party/2411d70acb18.txt), [179c83ef07a5](third-party/179c83ef07a5.txt), [cc367a7134c2](third-party/cc367a7134c2.txt) |
| Cargo | [range-alloc 0.1.5](https://crates.io/crates/range-alloc/0.1.5) | MIT OR Apache-2.0 | [4bf96504d6e8](third-party/4bf96504d6e8.txt), [599a91d1bede](third-party/599a91d1bede.txt) |
| Cargo | [raw-window-handle 0.6.2](https://crates.io/crates/raw-window-handle/0.6.2) | MIT OR Apache-2.0 OR Zlib | [4bf96504d6e8](third-party/4bf96504d6e8.txt), [aa69fda6dd94](third-party/aa69fda6dd94.txt), [81976b4834c3](third-party/81976b4834c3.txt) |
| Cargo | [raw-window-metal 1.1.0](https://crates.io/crates/raw-window-metal/1.1.0) | MIT OR Apache-2.0 | [283ea6cc2997](third-party/283ea6cc2997.txt), [21a2121221d2](third-party/21a2121221d2.txt) |
| Cargo | [read-fonts 0.39.2](https://crates.io/crates/read-fonts/0.39.2) | MIT OR Apache-2.0 | [bfa7ed27d2b0](third-party/bfa7ed27d2b0.txt), [163aebd02543](third-party/163aebd02543.txt) |
| Cargo | [redox_syscall 0.4.1](https://crates.io/crates/redox_syscall/0.4.1) | MIT | [fde59e25bf53](third-party/fde59e25bf53.txt) |
| Cargo | [redox_syscall 0.5.18](https://crates.io/crates/redox_syscall/0.5.18) | MIT | [fde59e25bf53](third-party/fde59e25bf53.txt) |
| Cargo | [redox_syscall 0.9.5](https://crates.io/crates/redox_syscall/0.9.5) | MIT | [fde59e25bf53](third-party/fde59e25bf53.txt) |
| Cargo | [redox_users 0.5.3](https://crates.io/crates/redox_users/0.5.3) | MIT | [157e9bc5ce84](third-party/157e9bc5ce84.txt) |
| Cargo | [ref-cast 1.0.27](https://crates.io/crates/ref-cast/1.0.27) | MIT OR Apache-2.0 | [85ad950cce87](third-party/85ad950cce87.txt), [30fefc3a7d6a](third-party/30fefc3a7d6a.txt) |
| Cargo | [ref-cast-impl 1.0.27](https://crates.io/crates/ref-cast-impl/1.0.27) | MIT OR Apache-2.0 | [85ad950cce87](third-party/85ad950cce87.txt), [30fefc3a7d6a](third-party/30fefc3a7d6a.txt) |
| Cargo | [regex 1.13.2](https://crates.io/crates/regex/1.13.2) | MIT OR Apache-2.0 | [954f335b8baf](third-party/954f335b8baf.txt), [14435fbcd271](third-party/14435fbcd271.txt) |
| Cargo | [regex-automata 0.4.19](https://crates.io/crates/regex-automata/0.4.19) | MIT OR Apache-2.0 | [954f335b8baf](third-party/954f335b8baf.txt), [14435fbcd271](third-party/14435fbcd271.txt) |
| Cargo | [regex-syntax 0.8.12](https://crates.io/crates/regex-syntax/0.8.12) | MIT OR Apache-2.0 | [954f335b8baf](third-party/954f335b8baf.txt), [14435fbcd271](third-party/14435fbcd271.txt) |
| Cargo | [renderdoc-sys 1.1.0](https://crates.io/crates/renderdoc-sys/1.1.0) | MIT OR Apache-2.0 | [954f335b8baf](third-party/954f335b8baf.txt), [1d0205011bca](third-party/1d0205011bca.txt) |
| Cargo | [reqwest 0.13.5](https://crates.io/crates/reqwest/0.13.5) | MIT OR Apache-2.0 | [5c3866f31ed2](third-party/5c3866f31ed2.txt), [bde59a7e336f](third-party/bde59a7e336f.txt) |
| Cargo | [resvg 0.45.1](https://crates.io/crates/resvg/0.45.1) | Apache-2.0 OR MIT | [4bf96504d6e8](third-party/4bf96504d6e8.txt), [bf23df5f4fa1](third-party/bf23df5f4fa1.txt) |
| Cargo | [rfd 0.15.4](https://crates.io/crates/rfd/0.15.4) | MIT | [1a6dd9555214](third-party/1a6dd9555214.txt) |
| Cargo | [rgb 0.8.53](https://crates.io/crates/rgb/0.8.53) | MIT | [c7d50fa44b04](third-party/c7d50fa44b04.txt) |
| Cargo | [roxmltree 0.20.0](https://crates.io/crates/roxmltree/0.20.0) | MIT OR Apache-2.0 | [954f335b8baf](third-party/954f335b8baf.txt), [92f2a160c78f](third-party/92f2a160c78f.txt) |
| Cargo | [roxmltree 0.21.3](https://crates.io/crates/roxmltree/0.21.3) | MIT OR Apache-2.0 | [954f335b8baf](third-party/954f335b8baf.txt), [92f2a160c78f](third-party/92f2a160c78f.txt) |
| Cargo | [rusqlite 0.32.1](https://crates.io/crates/rusqlite/0.32.1) | MIT | [1b22c7467645](third-party/1b22c7467645.txt) |
| Cargo | [rustc-hash 1.1.0](https://crates.io/crates/rustc-hash/1.1.0) | Apache-2.0/MIT | [954f335b8baf](third-party/954f335b8baf.txt), [30fefc3a7d6a](third-party/30fefc3a7d6a.txt) |
| Cargo | [rustc-hash 2.1.4](https://crates.io/crates/rustc-hash/2.1.4) | Apache-2.0 OR MIT | [85ad950cce87](third-party/85ad950cce87.txt), [30fefc3a7d6a](third-party/30fefc3a7d6a.txt) |
| Cargo | [rustc_version 0.4.1](https://crates.io/crates/rustc_version/0.4.1) | MIT OR Apache-2.0 | [954f335b8baf](third-party/954f335b8baf.txt), [8d1f81ea4e87](third-party/8d1f81ea4e87.txt) |
| Cargo | [rustix 0.38.44](https://crates.io/crates/rustix/0.38.44) | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | [fde2a68c47d2](third-party/fde2a68c47d2.txt), [954f335b8baf](third-party/954f335b8baf.txt), [2f213ec6b135](third-party/2f213ec6b135.txt), [30fefc3a7d6a](third-party/30fefc3a7d6a.txt) |
| Cargo | [rustix 1.1.5](https://crates.io/crates/rustix/1.1.5) | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | [fde2a68c47d2](third-party/fde2a68c47d2.txt), [954f335b8baf](third-party/954f335b8baf.txt), [2f213ec6b135](third-party/2f213ec6b135.txt), [30fefc3a7d6a](third-party/30fefc3a7d6a.txt) |
| Cargo | [rustversion 1.0.23](https://crates.io/crates/rustversion/1.0.23) | MIT OR Apache-2.0 | [85ad950cce87](third-party/85ad950cce87.txt), [30fefc3a7d6a](third-party/30fefc3a7d6a.txt) |
| Cargo | [rustybuzz 0.20.1](https://crates.io/crates/rustybuzz/0.20.1) | MIT | [31b628c2f6d7](third-party/31b628c2f6d7.txt) |
| Cargo | [ryu 1.0.23](https://crates.io/crates/ryu/1.0.23) | Apache-2.0 OR BSL-1.0 | [85ad950cce87](third-party/85ad950cce87.txt), [8d8291caf1ce](third-party/8d8291caf1ce.txt) |
| Cargo | [same-file 1.0.6](https://crates.io/crates/same-file/1.0.6) | Unlicense/MIT | [65314a6c9668](third-party/65314a6c9668.txt), [739620ea44ad](third-party/739620ea44ad.txt), [ca2abdf69588](third-party/ca2abdf69588.txt) |
| Cargo | [schemars 0.8.22](https://crates.io/crates/schemars/0.8.22) | MIT | [1ddb39b2b497](third-party/1ddb39b2b497.txt) |
| Cargo | [schemars 0.9.0](https://crates.io/crates/schemars/0.9.0) | MIT | [1ddb39b2b497](third-party/1ddb39b2b497.txt) |
| Cargo | [schemars 1.2.3](https://crates.io/crates/schemars/1.2.3) | MIT | [1ddb39b2b497](third-party/1ddb39b2b497.txt) |
| Cargo | [schemars_derive 0.8.22](https://crates.io/crates/schemars_derive/0.8.22) | MIT | [1ddb39b2b497](third-party/1ddb39b2b497.txt) |
| Cargo | [scoped-tls 1.0.1](https://crates.io/crates/scoped-tls/1.0.1) | MIT/Apache-2.0 | [954f335b8baf](third-party/954f335b8baf.txt), [84e1bbfebd74](third-party/84e1bbfebd74.txt) |
| Cargo | [scopeguard 1.2.0](https://crates.io/crates/scopeguard/1.2.0) | MIT OR Apache-2.0 | [954f335b8baf](third-party/954f335b8baf.txt), [1a6aa2616e74](third-party/1a6aa2616e74.txt) |
| Cargo | [sctk-adwaita 0.10.1](https://crates.io/crates/sctk-adwaita/0.10.1) | MIT | [1a6dd9555214](third-party/1a6dd9555214.txt) |
| Cargo | [selectors 0.36.1](https://crates.io/crates/selectors/0.36.1) | MPL-2.0 | [c76f740d1521](third-party/c76f740d1521.txt) |
| Cargo | [semver 1.0.28](https://crates.io/crates/semver/1.0.28) | MIT OR Apache-2.0 | [85ad950cce87](third-party/85ad950cce87.txt), [30fefc3a7d6a](third-party/30fefc3a7d6a.txt) |
| Cargo | [serde 1.0.229](https://crates.io/crates/serde/1.0.229) | MIT OR Apache-2.0 | [85ad950cce87](third-party/85ad950cce87.txt), [30fefc3a7d6a](third-party/30fefc3a7d6a.txt) |
| Cargo | [serde-untagged 0.1.9](https://crates.io/crates/serde-untagged/0.1.9) | MIT OR Apache-2.0 | [85ad950cce87](third-party/85ad950cce87.txt), [30fefc3a7d6a](third-party/30fefc3a7d6a.txt) |
| Cargo | [serde_core 1.0.229](https://crates.io/crates/serde_core/1.0.229) | MIT OR Apache-2.0 | [85ad950cce87](third-party/85ad950cce87.txt), [30fefc3a7d6a](third-party/30fefc3a7d6a.txt) |
| Cargo | [serde_derive 1.0.229](https://crates.io/crates/serde_derive/1.0.229) | MIT OR Apache-2.0 | [85ad950cce87](third-party/85ad950cce87.txt), [30fefc3a7d6a](third-party/30fefc3a7d6a.txt) |
| Cargo | [serde_derive_internals 0.29.1](https://crates.io/crates/serde_derive_internals/0.29.1) | MIT OR Apache-2.0 | [85ad950cce87](third-party/85ad950cce87.txt), [30fefc3a7d6a](third-party/30fefc3a7d6a.txt) |
| Cargo | [serde_json 1.0.154](https://crates.io/crates/serde_json/1.0.154) | MIT OR Apache-2.0 | [85ad950cce87](third-party/85ad950cce87.txt), [30fefc3a7d6a](third-party/30fefc3a7d6a.txt) |
| Cargo | [serde_repr 0.1.21](https://crates.io/crates/serde_repr/0.1.21) | MIT OR Apache-2.0 | [85ad950cce87](third-party/85ad950cce87.txt), [30fefc3a7d6a](third-party/30fefc3a7d6a.txt) |
| Cargo | [serde_spanned 0.6.9](https://crates.io/crates/serde_spanned/0.6.9) | MIT OR Apache-2.0 | [6dc0e068dcf3](third-party/6dc0e068dcf3.txt), [4498464c2864](third-party/4498464c2864.txt) |
| Cargo | [serde_spanned 1.1.3](https://crates.io/crates/serde_spanned/1.1.3) | MIT OR Apache-2.0 | [9b689eac99cd](third-party/9b689eac99cd.txt), [4498464c2864](third-party/4498464c2864.txt) |
| Cargo | [serde_with 3.17.0](https://crates.io/crates/serde_with/3.17.0) | MIT OR Apache-2.0 | [954f335b8baf](third-party/954f335b8baf.txt), [fdd1c2117bcf](third-party/fdd1c2117bcf.txt) |
| Cargo | [serde_with_macros 3.17.0](https://crates.io/crates/serde_with_macros/3.17.0) | MIT OR Apache-2.0 | [954f335b8baf](third-party/954f335b8baf.txt), [fdd1c2117bcf](third-party/fdd1c2117bcf.txt) |
| Cargo | [serialize-to-javascript 0.1.2](https://crates.io/crates/serialize-to-javascript/0.1.2) | MIT OR Apache-2.0 | [283ea6cc2997](third-party/283ea6cc2997.txt), [777eb7417541](third-party/777eb7417541.txt) |
| Cargo | [serialize-to-javascript-impl 0.1.2](https://crates.io/crates/serialize-to-javascript-impl/0.1.2) | MIT OR Apache-2.0 | [283ea6cc2997](third-party/283ea6cc2997.txt), [777eb7417541](third-party/777eb7417541.txt) |
| Cargo | [servo_arc 0.4.3](https://crates.io/crates/servo_arc/0.4.3) | MIT OR Apache-2.0 | [954f335b8baf](third-party/954f335b8baf.txt), [30fefc3a7d6a](third-party/30fefc3a7d6a.txt) |
| Cargo | [sha1_smol 1.0.1](https://crates.io/crates/sha1_smol/1.0.1) | BSD-3-Clause | [f7f7242d53eb](third-party/f7f7242d53eb.txt) |
| Cargo | [sha2 0.10.9](https://crates.io/crates/sha2/0.10.9) | MIT OR Apache-2.0 | [e8541ea93f02](third-party/e8541ea93f02.txt), [4031faf6212e](third-party/4031faf6212e.txt) |
| Cargo | [shlex 2.0.1](https://crates.io/crates/shlex/2.0.1) | MIT OR Apache-2.0 | [a759ce38c686](third-party/a759ce38c686.txt), [cc5ba5589dfb](third-party/cc5ba5589dfb.txt) |
| Cargo | [signal-hook-registry 1.4.9](https://crates.io/crates/signal-hook-registry/1.4.9) | MIT OR Apache-2.0 | [954f335b8baf](third-party/954f335b8baf.txt), [aaac889d0a4a](third-party/aaac889d0a4a.txt) |
| Cargo | [simd-adler32 0.3.10](https://crates.io/crates/simd-adler32/0.3.10) | MIT | [627eff66d6c4](third-party/627eff66d6c4.txt) |
| Cargo | [simd_cesu8 1.2.0](https://crates.io/crates/simd_cesu8/1.2.0) | Apache-2.0 OR MIT | [954f335b8baf](third-party/954f335b8baf.txt), [30fefc3a7d6a](third-party/30fefc3a7d6a.txt) |
| Cargo | [simdutf8 0.1.5](https://crates.io/crates/simdutf8/0.1.5) | MIT OR Apache-2.0 | [4bf96504d6e8](third-party/4bf96504d6e8.txt), [1847e0e06981](third-party/1847e0e06981.txt) |
| Cargo | [simplecss 0.2.2](https://crates.io/crates/simplecss/0.2.2) | Apache-2.0 OR MIT | [954f335b8baf](third-party/954f335b8baf.txt), [c1ecaa7721a2](third-party/c1ecaa7721a2.txt) |
| Cargo | [siphasher 1.0.4](https://crates.io/crates/siphasher/1.0.4) | MIT OR Apache-2.0 | [24e26e8fb783](third-party/24e26e8fb783.txt), [283ea6cc2997](third-party/283ea6cc2997.txt), [21a2121221d2](third-party/21a2121221d2.txt) |
| Cargo | [skrifa 0.42.1](https://crates.io/crates/skrifa/0.42.1) | MIT OR Apache-2.0 | [bfa7ed27d2b0](third-party/bfa7ed27d2b0.txt), [163aebd02543](third-party/163aebd02543.txt) |
| Cargo | [slab 0.4.12](https://crates.io/crates/slab/0.4.12) | MIT | [12c7116c4425](third-party/12c7116c4425.txt) |
| Cargo | [slotmap 1.1.1](https://crates.io/crates/slotmap/1.1.1) | Zlib | [0825a545d3d5](third-party/0825a545d3d5.txt) |
| Cargo | [smallvec 1.16.3](https://crates.io/crates/smallvec/1.16.3) | MIT OR Apache-2.0 | [954f335b8baf](third-party/954f335b8baf.txt), [7f194ae45c25](third-party/7f194ae45c25.txt) |
| Cargo | [smithay-client-toolkit 0.19.2](https://crates.io/crates/smithay-client-toolkit/0.19.2) | MIT | [13c0147abe1c](third-party/13c0147abe1c.txt) |
| Cargo | [smol_str 0.2.2](https://crates.io/crates/smol_str/0.2.2) | MIT OR Apache-2.0 | [954f335b8baf](third-party/954f335b8baf.txt), [30fefc3a7d6a](third-party/30fefc3a7d6a.txt) |
| Cargo | [socket2 0.6.5](https://crates.io/crates/socket2/0.6.5) | MIT OR Apache-2.0 | [954f335b8baf](third-party/954f335b8baf.txt), [84e1bbfebd74](third-party/84e1bbfebd74.txt) |
| Cargo | [softbuffer 0.4.8](https://crates.io/crates/softbuffer/0.4.8) | MIT OR Apache-2.0 | [1fc3bc7f4a1b](third-party/1fc3bc7f4a1b.txt), [f8babf2965a4](third-party/f8babf2965a4.txt) |
| Cargo | [soup3 0.5.0](https://crates.io/crates/soup3/0.5.0) | MIT | [4603441e4a5a](third-party/4603441e4a5a.txt) |
| Cargo | [soup3-sys 0.5.0](https://crates.io/crates/soup3-sys/0.5.0) | MIT | [4603441e4a5a](third-party/4603441e4a5a.txt) |
| Cargo | [spirv 0.4.0+sdk-1.4.341.0](https://crates.io/crates/spirv/0.4.0+sdk-1.4.341.0) | Apache-2.0 | [85ad950cce87](third-party/85ad950cce87.txt) |
| Cargo | [stable_deref_trait 1.2.1](https://crates.io/crates/stable_deref_trait/1.2.1) | MIT OR Apache-2.0 | [954f335b8baf](third-party/954f335b8baf.txt), [5e05b024f653](third-party/5e05b024f653.txt) |
| Cargo | [static_assertions 1.1.0](https://crates.io/crates/static_assertions/1.1.0) | MIT OR Apache-2.0 | [283ea6cc2997](third-party/283ea6cc2997.txt), [95a6a71a30f3](third-party/95a6a71a30f3.txt) |
| Cargo | [strict-num 0.1.1](https://crates.io/crates/strict-num/0.1.1) | MIT | [d6629d8c4e7d](third-party/d6629d8c4e7d.txt) |
| Cargo | [string_cache 0.9.0](https://crates.io/crates/string_cache/0.9.0) | MIT OR Apache-2.0 | [954f335b8baf](third-party/954f335b8baf.txt), [3bfacc197ff2](third-party/3bfacc197ff2.txt) |
| Cargo | [string_cache_codegen 0.6.1](https://crates.io/crates/string_cache_codegen/0.6.1) | MIT OR Apache-2.0 | [954f335b8baf](third-party/954f335b8baf.txt), [3bfacc197ff2](third-party/3bfacc197ff2.txt) |
| Cargo | [strsim 0.11.1](https://crates.io/crates/strsim/0.11.1) | MIT | [8fd8980cab89](third-party/8fd8980cab89.txt) |
| Cargo | [subsetter 0.2.6](https://crates.io/crates/subsetter/0.2.6) | MIT OR Apache-2.0 | [85ad950cce87](third-party/85ad950cce87.txt), [1847e0e06981](third-party/1847e0e06981.txt), [964bdfcb8d8f](third-party/964bdfcb8d8f.txt) |
| Cargo | [svg2pdf 0.13.0](https://crates.io/crates/svg2pdf/0.13.0) | MIT OR Apache-2.0 | [85ad950cce87](third-party/85ad950cce87.txt), [1847e0e06981](third-party/1847e0e06981.txt), [74544feeaa20](third-party/74544feeaa20.txt) |
| Cargo | [svgtypes 0.15.3](https://crates.io/crates/svgtypes/0.15.3) | Apache-2.0 OR MIT | [954f335b8baf](third-party/954f335b8baf.txt), [0b3a181cccee](third-party/0b3a181cccee.txt) |
| Cargo | [swift-rs 1.0.9](https://crates.io/crates/swift-rs/1.0.9) | MIT OR Apache-2.0 | [e88bc3fa7f78](third-party/e88bc3fa7f78.txt), [7593ea50d2d4](third-party/7593ea50d2d4.txt) |
| Cargo | [syn 1.0.109](https://crates.io/crates/syn/1.0.109) | MIT OR Apache-2.0 | [954f335b8baf](third-party/954f335b8baf.txt), [30fefc3a7d6a](third-party/30fefc3a7d6a.txt) |
| Cargo | [syn 2.0.119](https://crates.io/crates/syn/2.0.119) | MIT OR Apache-2.0 | [85ad950cce87](third-party/85ad950cce87.txt), [30fefc3a7d6a](third-party/30fefc3a7d6a.txt) |
| Cargo | [syn 3.0.9](https://crates.io/crates/syn/3.0.9) | MIT OR Apache-2.0 | [85ad950cce87](third-party/85ad950cce87.txt), [30fefc3a7d6a](third-party/30fefc3a7d6a.txt) |
| Cargo | [sync_wrapper 1.0.3](https://crates.io/crates/sync_wrapper/1.0.3) | Apache-2.0 | [4bf96504d6e8](third-party/4bf96504d6e8.txt) |
| Cargo | [synstructure 0.14.0](https://crates.io/crates/synstructure/0.14.0) | MIT | [3a036676ec8c](third-party/3a036676ec8c.txt) |
| Cargo | [system-deps 6.2.2](https://crates.io/crates/system-deps/6.2.2) | MIT OR Apache-2.0 | [954f335b8baf](third-party/954f335b8baf.txt), [30fefc3a7d6a](third-party/30fefc3a7d6a.txt) |
| Cargo | [tao 0.35.3](https://crates.io/crates/tao/0.35.3) | Apache-2.0 | [6dc0e068dcf3](third-party/6dc0e068dcf3.txt), [28694f36acab](third-party/28694f36acab.txt) |
| Cargo | [tao-macros 0.1.4](https://crates.io/crates/tao-macros/0.1.4) | MIT OR Apache-2.0 | [954f335b8baf](third-party/954f335b8baf.txt), [26e6f69cf1f6](third-party/26e6f69cf1f6.txt), [1d5680a70055](third-party/1d5680a70055.txt) |
| Cargo | [target-lexicon 0.12.16](https://crates.io/crates/target-lexicon/0.12.16) | Apache-2.0 WITH LLVM-exception | [2f213ec6b135](third-party/2f213ec6b135.txt) |
| Cargo | [tauri 2.11.6](https://crates.io/crates/tauri/2.11.6) | Apache-2.0 OR MIT | [4bf96504d6e8](third-party/4bf96504d6e8.txt), [89ff9689dcf9](third-party/89ff9689dcf9.txt) |
| Cargo | [tauri-build 2.6.3](https://crates.io/crates/tauri-build/2.6.3) | Apache-2.0 OR MIT | [4bf96504d6e8](third-party/4bf96504d6e8.txt), [89ff9689dcf9](third-party/89ff9689dcf9.txt) |
| Cargo | [tauri-codegen 2.6.3](https://crates.io/crates/tauri-codegen/2.6.3) | Apache-2.0 OR MIT | [4bf96504d6e8](third-party/4bf96504d6e8.txt), [89ff9689dcf9](third-party/89ff9689dcf9.txt) |
| Cargo | [tauri-macros 2.6.3](https://crates.io/crates/tauri-macros/2.6.3) | Apache-2.0 OR MIT | [4bf96504d6e8](third-party/4bf96504d6e8.txt), [89ff9689dcf9](third-party/89ff9689dcf9.txt) |
| Cargo | [tauri-runtime 2.11.3](https://crates.io/crates/tauri-runtime/2.11.3) | Apache-2.0 OR MIT | [4bf96504d6e8](third-party/4bf96504d6e8.txt), [89ff9689dcf9](third-party/89ff9689dcf9.txt) |
| Cargo | [tauri-runtime-wry 2.11.4](https://crates.io/crates/tauri-runtime-wry/2.11.4) | Apache-2.0 OR MIT | [4bf96504d6e8](third-party/4bf96504d6e8.txt), [89ff9689dcf9](third-party/89ff9689dcf9.txt) |
| Cargo | [tauri-utils 2.9.3](https://crates.io/crates/tauri-utils/2.9.3) | Apache-2.0 OR MIT | [4bf96504d6e8](third-party/4bf96504d6e8.txt), [89ff9689dcf9](third-party/89ff9689dcf9.txt) |
| Cargo | [tauri-winres 0.3.7](https://crates.io/crates/tauri-winres/0.3.7) | MIT | [a2c382fbddcc](third-party/a2c382fbddcc.txt) |
| Cargo | [tempfile 3.27.0](https://crates.io/crates/tempfile/3.27.0) | MIT OR Apache-2.0 | [954f335b8baf](third-party/954f335b8baf.txt), [7bdd5c5e8ad0](third-party/7bdd5c5e8ad0.txt) |
| Cargo | [tendril 0.5.1](https://crates.io/crates/tendril/0.5.1) | MIT OR Apache-2.0 | [954f335b8baf](third-party/954f335b8baf.txt), [dfa7fbad0178](third-party/dfa7fbad0178.txt) |
| Cargo | [termcolor 1.4.1](https://crates.io/crates/termcolor/1.4.1) | Unlicense OR MIT | [65314a6c9668](third-party/65314a6c9668.txt), [154c1af2b38e](third-party/154c1af2b38e.txt), [ca2abdf69588](third-party/ca2abdf69588.txt) |
| Cargo | [thiserror 1.0.69](https://crates.io/crates/thiserror/1.0.69) | MIT OR Apache-2.0 | [85ad950cce87](third-party/85ad950cce87.txt), [30fefc3a7d6a](third-party/30fefc3a7d6a.txt) |
| Cargo | [thiserror 2.0.21](https://crates.io/crates/thiserror/2.0.21) | MIT OR Apache-2.0 | [85ad950cce87](third-party/85ad950cce87.txt), [30fefc3a7d6a](third-party/30fefc3a7d6a.txt) |
| Cargo | [thiserror-impl 1.0.69](https://crates.io/crates/thiserror-impl/1.0.69) | MIT OR Apache-2.0 | [85ad950cce87](third-party/85ad950cce87.txt), [30fefc3a7d6a](third-party/30fefc3a7d6a.txt) |
| Cargo | [thiserror-impl 2.0.21](https://crates.io/crates/thiserror-impl/2.0.21) | MIT OR Apache-2.0 | [85ad950cce87](third-party/85ad950cce87.txt), [30fefc3a7d6a](third-party/30fefc3a7d6a.txt) |
| Cargo | [time 0.3.45](https://crates.io/crates/time/0.3.45) | MIT OR Apache-2.0 | [4bf96504d6e8](third-party/4bf96504d6e8.txt), [7fdbca77dec6](third-party/7fdbca77dec6.txt) |
| Cargo | [time-core 0.1.7](https://crates.io/crates/time-core/0.1.7) | MIT OR Apache-2.0 | [4bf96504d6e8](third-party/4bf96504d6e8.txt), [7fdbca77dec6](third-party/7fdbca77dec6.txt) |
| Cargo | [time-macros 0.2.25](https://crates.io/crates/time-macros/0.2.25) | MIT OR Apache-2.0 | [4bf96504d6e8](third-party/4bf96504d6e8.txt), [7fdbca77dec6](third-party/7fdbca77dec6.txt) |
| Cargo | [tiny-skia 0.11.4](https://crates.io/crates/tiny-skia/0.11.4) | BSD-3-Clause | [b6300e2c10f1](third-party/b6300e2c10f1.txt) |
| Cargo | [tiny-skia-path 0.11.4](https://crates.io/crates/tiny-skia-path/0.11.4) | BSD-3-Clause | [b6300e2c10f1](third-party/b6300e2c10f1.txt) |
| Cargo | [tiny_http 0.12.0](https://crates.io/crates/tiny_http/0.12.0) | MIT OR Apache-2.0 | [954f335b8baf](third-party/954f335b8baf.txt), [4f6ec25394d4](third-party/4f6ec25394d4.txt) |
| Cargo | [tinystr 0.8.5](https://crates.io/crates/tinystr/0.8.5) | Unicode-3.0 | [cde87abe221f](third-party/cde87abe221f.txt) |
| Cargo | [tinyvec 1.13.3](https://crates.io/crates/tinyvec/1.13.3) | Zlib OR Apache-2.0 OR MIT | [283ea6cc2997](third-party/283ea6cc2997.txt), [bccaa8b6c09f](third-party/bccaa8b6c09f.txt), [943f36fd309f](third-party/943f36fd309f.txt) |
| Cargo | [tokio 1.53.3](https://crates.io/crates/tokio/1.53.3) | MIT | [3e1bef82aa0d](third-party/3e1bef82aa0d.txt) |
| Cargo | [tokio-util 0.7.20](https://crates.io/crates/tokio-util/0.7.20) | MIT | [3e1bef82aa0d](third-party/3e1bef82aa0d.txt) |
| Cargo | [toml 0.8.2](https://crates.io/crates/toml/0.8.2) | MIT OR Apache-2.0 | [6dc0e068dcf3](third-party/6dc0e068dcf3.txt), [4498464c2864](third-party/4498464c2864.txt) |
| Cargo | [toml 0.9.12+spec-1.1.0](https://crates.io/crates/toml/0.9.12+spec-1.1.0) | MIT OR Apache-2.0 | [6dc0e068dcf3](third-party/6dc0e068dcf3.txt), [4498464c2864](third-party/4498464c2864.txt) |
| Cargo | [toml 1.2.0+spec-1.1.0](https://crates.io/crates/toml/1.2.0+spec-1.1.0) | MIT OR Apache-2.0 | [9b689eac99cd](third-party/9b689eac99cd.txt), [4498464c2864](third-party/4498464c2864.txt) |
| Cargo | [toml_datetime 0.6.3](https://crates.io/crates/toml_datetime/0.6.3) | MIT OR Apache-2.0 | [954f335b8baf](third-party/954f335b8baf.txt), [84e1bbfebd74](third-party/84e1bbfebd74.txt) |
| Cargo | [toml_datetime 0.7.5+spec-1.1.0](https://crates.io/crates/toml_datetime/0.7.5+spec-1.1.0) | MIT OR Apache-2.0 | [6dc0e068dcf3](third-party/6dc0e068dcf3.txt), [4498464c2864](third-party/4498464c2864.txt) |
| Cargo | [toml_datetime 1.1.2+spec-1.1.0](https://crates.io/crates/toml_datetime/1.1.2+spec-1.1.0) | MIT OR Apache-2.0 | [9b689eac99cd](third-party/9b689eac99cd.txt), [4498464c2864](third-party/4498464c2864.txt) |
| Cargo | [toml_edit 0.19.15](https://crates.io/crates/toml_edit/0.19.15) | MIT OR Apache-2.0 | [6dc0e068dcf3](third-party/6dc0e068dcf3.txt), [4498464c2864](third-party/4498464c2864.txt) |
| Cargo | [toml_edit 0.20.2](https://crates.io/crates/toml_edit/0.20.2) | MIT OR Apache-2.0 | [6dc0e068dcf3](third-party/6dc0e068dcf3.txt), [4498464c2864](third-party/4498464c2864.txt) |
| Cargo | [toml_edit 0.25.17+spec-1.1.0](https://crates.io/crates/toml_edit/0.25.17+spec-1.1.0) | MIT OR Apache-2.0 | [9b689eac99cd](third-party/9b689eac99cd.txt), [4498464c2864](third-party/4498464c2864.txt) |
| Cargo | [toml_parser 1.1.5+spec-1.1.0](https://crates.io/crates/toml_parser/1.1.5+spec-1.1.0) | MIT OR Apache-2.0 | [9b689eac99cd](third-party/9b689eac99cd.txt), [4498464c2864](third-party/4498464c2864.txt) |
| Cargo | [toml_writer 1.2.0+spec-1.1.0](https://crates.io/crates/toml_writer/1.2.0+spec-1.1.0) | MIT OR Apache-2.0 | [9b689eac99cd](third-party/9b689eac99cd.txt), [4498464c2864](third-party/4498464c2864.txt) |
| Cargo | [tower 0.5.3](https://crates.io/crates/tower/0.5.3) | MIT | [da6b30502bad](third-party/da6b30502bad.txt) |
| Cargo | [tower-http 0.6.11](https://crates.io/crates/tower-http/0.6.11) | MIT | [edd4b164997f](third-party/edd4b164997f.txt) |
| Cargo | [tower-layer 0.3.3](https://crates.io/crates/tower-layer/0.3.3) | MIT | [da6b30502bad](third-party/da6b30502bad.txt) |
| Cargo | [tower-service 0.3.3](https://crates.io/crates/tower-service/0.3.3) | MIT | [da6b30502bad](third-party/da6b30502bad.txt) |
| Cargo | [tracing 0.1.44](https://crates.io/crates/tracing/0.1.44) | MIT | [c1e08ee9a728](third-party/c1e08ee9a728.txt) |
| Cargo | [tracing-attributes 0.1.31](https://crates.io/crates/tracing-attributes/0.1.31) | MIT | [c1e08ee9a728](third-party/c1e08ee9a728.txt) |
| Cargo | [tracing-core 0.1.36](https://crates.io/crates/tracing-core/0.1.36) | MIT | [c1e08ee9a728](third-party/c1e08ee9a728.txt) |
| Cargo | [tray-icon 0.24.2](https://crates.io/crates/tray-icon/0.24.2) | MIT OR Apache-2.0 | [954f335b8baf](third-party/954f335b8baf.txt), [859a90323b68](third-party/859a90323b68.txt), [6c1e5d0ccf5e](third-party/6c1e5d0ccf5e.txt) |
| Cargo | [try-lock 0.2.5](https://crates.io/crates/try-lock/0.2.5) | MIT | [381f992f70f7](third-party/381f992f70f7.txt) |
| Cargo | [ttf-parser 0.25.1](https://crates.io/crates/ttf-parser/0.25.1) | MIT OR Apache-2.0 | [954f335b8baf](third-party/954f335b8baf.txt), [0b3a181cccee](third-party/0b3a181cccee.txt) |
| Cargo | [typeid 1.0.3](https://crates.io/crates/typeid/1.0.3) | MIT OR Apache-2.0 | [85ad950cce87](third-party/85ad950cce87.txt), [30fefc3a7d6a](third-party/30fefc3a7d6a.txt) |
| Cargo | [typenum 1.20.1](https://crates.io/crates/typenum/1.20.1) | MIT OR Apache-2.0 | [db11fec99467](third-party/db11fec99467.txt), [65dc2a869ff7](third-party/65dc2a869ff7.txt), [87ebb37988ef](third-party/87ebb37988ef.txt) |
| Cargo | [uds_windows 1.2.1](https://crates.io/crates/uds_windows/1.2.1) | MIT | [8e1c6bd583a7](third-party/8e1c6bd583a7.txt) |
| Cargo | [unic-char-property 0.9.0](https://crates.io/crates/unic-char-property/0.9.0) | MIT/Apache-2.0 | [85ad950cce87](third-party/85ad950cce87.txt) |
| Cargo | [unic-char-range 0.9.0](https://crates.io/crates/unic-char-range/0.9.0) | MIT/Apache-2.0 | [85ad950cce87](third-party/85ad950cce87.txt) |
| Cargo | [unic-common 0.9.0](https://crates.io/crates/unic-common/0.9.0) | MIT/Apache-2.0 | [85ad950cce87](third-party/85ad950cce87.txt) |
| Cargo | [unic-ucd-ident 0.9.0](https://crates.io/crates/unic-ucd-ident/0.9.0) | MIT/Apache-2.0 | [85ad950cce87](third-party/85ad950cce87.txt) |
| Cargo | [unic-ucd-version 0.9.0](https://crates.io/crates/unic-ucd-version/0.9.0) | MIT/Apache-2.0 | [85ad950cce87](third-party/85ad950cce87.txt) |
| Cargo | [unicode-bidi 0.3.18](https://crates.io/crates/unicode-bidi/0.3.18) | MIT OR Apache-2.0 | [7c7940368dc9](third-party/7c7940368dc9.txt), [954f335b8baf](third-party/954f335b8baf.txt), [033a9383ff21](third-party/033a9383ff21.txt) |
| Cargo | [unicode-bidi-mirroring 0.4.0](https://crates.io/crates/unicode-bidi-mirroring/0.4.0) | MIT/Apache-2.0 | [954f335b8baf](third-party/954f335b8baf.txt), [c80c671db143](third-party/c80c671db143.txt) |
| Cargo | [unicode-ccc 0.4.0](https://crates.io/crates/unicode-ccc/0.4.0) | MIT/Apache-2.0 | [954f335b8baf](third-party/954f335b8baf.txt), [c80c671db143](third-party/c80c671db143.txt) |
| Cargo | [unicode-ident 1.0.27](https://crates.io/crates/unicode-ident/1.0.27) | (MIT OR Apache-2.0) AND Unicode-3.0 | [85ad950cce87](third-party/85ad950cce87.txt), [30fefc3a7d6a](third-party/30fefc3a7d6a.txt), [361d79129578](third-party/361d79129578.txt) |
| Cargo | [unicode-properties 0.1.5](https://crates.io/crates/unicode-properties/0.1.5) | (MIT OR Apache-2.0) AND Unicode-3.0 | [20cec30ad778](third-party/20cec30ad778.txt), [954f335b8baf](third-party/954f335b8baf.txt), [033a9383ff21](third-party/033a9383ff21.txt), [8fa201617d2c](third-party/8fa201617d2c.txt) |
| Cargo | [unicode-script 0.5.9](https://crates.io/crates/unicode-script/0.5.9) | MIT OR Apache-2.0 | [a570e450131b](third-party/a570e450131b.txt), [66a2ea9ed607](third-party/66a2ea9ed607.txt) |
| Cargo | [unicode-segmentation 1.13.3](https://crates.io/crates/unicode-segmentation/1.13.3) | MIT OR Apache-2.0 | [20cec30ad778](third-party/20cec30ad778.txt), [954f335b8baf](third-party/954f335b8baf.txt), [033a9383ff21](third-party/033a9383ff21.txt) |
| Cargo | [unicode-vo 0.1.0](https://crates.io/crates/unicode-vo/0.1.0) | MIT/Apache-2.0 | [954f335b8baf](third-party/954f335b8baf.txt), [c1ecaa7721a2](third-party/c1ecaa7721a2.txt) |
| Cargo | [unicode-width 0.2.2](https://crates.io/crates/unicode-width/0.2.2) | MIT OR Apache-2.0 | [20cec30ad778](third-party/20cec30ad778.txt), [954f335b8baf](third-party/954f335b8baf.txt), [033a9383ff21](third-party/033a9383ff21.txt) |
| Cargo | [url 2.5.9](https://crates.io/crates/url/2.5.9) | MIT OR Apache-2.0 | [954f335b8baf](third-party/954f335b8baf.txt), [7a8093fb4a93](third-party/7a8093fb4a93.txt) |
| Cargo | [urlencoding 2.1.3](https://crates.io/crates/urlencoding/2.1.3) | MIT | [5df9b8726f15](third-party/5df9b8726f15.txt) |
| Cargo | [urlpattern 0.3.0](https://crates.io/crates/urlpattern/0.3.0) | MIT | [f2459c4b106b](third-party/f2459c4b106b.txt) |
| Cargo | [usvg 0.45.1](https://crates.io/crates/usvg/0.45.1) | Apache-2.0 OR MIT | [4bf96504d6e8](third-party/4bf96504d6e8.txt), [bf23df5f4fa1](third-party/bf23df5f4fa1.txt) |
| Cargo | [utf8_iter 1.1.0](https://crates.io/crates/utf8_iter/1.1.0) | Apache-2.0 OR MIT | [76c0e37c107d](third-party/76c0e37c107d.txt), [283ea6cc2997](third-party/283ea6cc2997.txt), [7dc2f6402447](third-party/7dc2f6402447.txt) |
| Cargo | [utf8parse 0.2.2](https://crates.io/crates/utf8parse/0.2.2) | Apache-2.0 OR MIT | [85ad950cce87](third-party/85ad950cce87.txt), [db2c904eb568](third-party/db2c904eb568.txt) |
| Cargo | [utf_types 1.0.0](https://crates.io/crates/utf_types/1.0.0) | Apache-2.0 OR MIT | [48fb3f740d15](third-party/48fb3f740d15.txt), [283ea6cc2997](third-party/283ea6cc2997.txt), [7dc2f6402447](third-party/7dc2f6402447.txt) |
| Cargo | [uuid 1.28.0](https://crates.io/crates/uuid/1.28.0) | Apache-2.0 OR MIT | [954f335b8baf](third-party/954f335b8baf.txt), [11cd7e6caed4](third-party/11cd7e6caed4.txt) |
| Cargo | [vcpkg 0.2.15](https://crates.io/crates/vcpkg/0.2.15) | MIT/Apache-2.0 | [954f335b8baf](third-party/954f335b8baf.txt), [6196143cbaf5](third-party/6196143cbaf5.txt) |
| Cargo | [version-compare 0.2.1](https://crates.io/crates/version-compare/0.2.1) | MIT | [2970d8b03b77](third-party/2970d8b03b77.txt) |
| Cargo | [version_check 0.9.5](https://crates.io/crates/version_check/0.9.5) | MIT/Apache-2.0 | [954f335b8baf](third-party/954f335b8baf.txt), [ed2fda479dac](third-party/ed2fda479dac.txt) |
| Cargo | [vswhom 0.1.0](https://crates.io/crates/vswhom/0.1.0) | MIT | [b9720ca7a91f](third-party/b9720ca7a91f.txt) |
| Cargo | [vswhom-sys 0.1.3](https://crates.io/crates/vswhom-sys/0.1.3) | MIT | [b9720ca7a91f](third-party/b9720ca7a91f.txt) |
| Cargo | [walkdir 2.5.0](https://crates.io/crates/walkdir/2.5.0) | Unlicense/MIT | [65314a6c9668](third-party/65314a6c9668.txt), [154c1af2b38e](third-party/154c1af2b38e.txt), [ca2abdf69588](third-party/ca2abdf69588.txt) |
| Cargo | [want 0.3.2](https://crates.io/crates/want/0.3.2) | MIT | [f7dfffe03f9f](third-party/f7dfffe03f9f.txt) |
| Cargo | [wasi 0.11.1+wasi-snapshot-preview1](https://crates.io/crates/wasi/0.11.1+wasi-snapshot-preview1) | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | [954f335b8baf](third-party/954f335b8baf.txt), [2f213ec6b135](third-party/2f213ec6b135.txt), [30fefc3a7d6a](third-party/30fefc3a7d6a.txt) |
| Cargo | [wasip2 1.0.1+wasi-0.2.4](https://crates.io/crates/wasip2/1.0.1+wasi-0.2.4) | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | [85ad950cce87](third-party/85ad950cce87.txt) |
| Cargo | [wasm-bindgen 0.2.129](https://crates.io/crates/wasm-bindgen/0.2.129) | MIT OR Apache-2.0 | [954f335b8baf](third-party/954f335b8baf.txt), [84e1bbfebd74](third-party/84e1bbfebd74.txt) |
| Cargo | [wasm-bindgen-futures 0.4.79](https://crates.io/crates/wasm-bindgen-futures/0.4.79) | MIT OR Apache-2.0 | [954f335b8baf](third-party/954f335b8baf.txt), [84e1bbfebd74](third-party/84e1bbfebd74.txt) |
| Cargo | [wasm-bindgen-macro 0.2.129](https://crates.io/crates/wasm-bindgen-macro/0.2.129) | MIT OR Apache-2.0 | [954f335b8baf](third-party/954f335b8baf.txt), [84e1bbfebd74](third-party/84e1bbfebd74.txt) |
| Cargo | [wasm-bindgen-macro-support 0.2.129](https://crates.io/crates/wasm-bindgen-macro-support/0.2.129) | MIT OR Apache-2.0 | [954f335b8baf](third-party/954f335b8baf.txt), [84e1bbfebd74](third-party/84e1bbfebd74.txt) |
| Cargo | [wasm-bindgen-shared 0.2.129](https://crates.io/crates/wasm-bindgen-shared/0.2.129) | MIT OR Apache-2.0 | [954f335b8baf](third-party/954f335b8baf.txt), [84e1bbfebd74](third-party/84e1bbfebd74.txt) |
| Cargo | [wasm-streams 0.5.0](https://crates.io/crates/wasm-streams/0.5.0) | MIT OR Apache-2.0 | [85ad950cce87](third-party/85ad950cce87.txt), [30fefc3a7d6a](third-party/30fefc3a7d6a.txt) |
| Cargo | [wayland-backend 0.3.17](https://crates.io/crates/wayland-backend/0.3.17) | MIT | [b5c6626f6831](third-party/b5c6626f6831.txt) |
| Cargo | [wayland-client 0.31.15](https://crates.io/crates/wayland-client/0.31.15) | MIT | [b5c6626f6831](third-party/b5c6626f6831.txt) |
| Cargo | [wayland-csd-frame 0.3.0](https://crates.io/crates/wayland-csd-frame/0.3.0) | MIT | [0e4063eaaed0](third-party/0e4063eaaed0.txt) |
| Cargo | [wayland-cursor 0.31.14](https://crates.io/crates/wayland-cursor/0.31.14) | MIT | [b5c6626f6831](third-party/b5c6626f6831.txt) |
| Cargo | [wayland-protocols 0.32.12](https://crates.io/crates/wayland-protocols/0.32.12) | MIT | [b5c6626f6831](third-party/b5c6626f6831.txt) |
| Cargo | [wayland-protocols-plasma 0.3.12](https://crates.io/crates/wayland-protocols-plasma/0.3.12) | MIT | [b5c6626f6831](third-party/b5c6626f6831.txt) |
| Cargo | [wayland-protocols-wlr 0.3.12](https://crates.io/crates/wayland-protocols-wlr/0.3.12) | MIT | [b5c6626f6831](third-party/b5c6626f6831.txt) |
| Cargo | [wayland-scanner 0.31.11](https://crates.io/crates/wayland-scanner/0.31.11) | MIT | [b5c6626f6831](third-party/b5c6626f6831.txt) |
| Cargo | [wayland-sys 0.31.11](https://crates.io/crates/wayland-sys/0.31.11) | MIT | [b5c6626f6831](third-party/b5c6626f6831.txt) |
| Cargo | [web-sys 0.3.106](https://crates.io/crates/web-sys/0.3.106) | MIT OR Apache-2.0 | [954f335b8baf](third-party/954f335b8baf.txt), [84e1bbfebd74](third-party/84e1bbfebd74.txt) |
| Cargo | [web-time 1.1.0](https://crates.io/crates/web-time/1.1.0) | MIT OR Apache-2.0 | [b7bb0c98ad20](third-party/b7bb0c98ad20.txt), [32ae0b6c9e4c](third-party/32ae0b6c9e4c.txt) |
| Cargo | [web_atoms 0.2.6](https://crates.io/crates/web_atoms/0.2.6) | MIT OR Apache-2.0 | [954f335b8baf](third-party/954f335b8baf.txt), [35af0fd88338](third-party/35af0fd88338.txt) |
| Cargo | [webkit2gtk 2.0.2](https://crates.io/crates/webkit2gtk/2.0.2) | MIT | [2b446734be0c](third-party/2b446734be0c.txt) |
| Cargo | [webkit2gtk-sys 2.0.2](https://crates.io/crates/webkit2gtk-sys/2.0.2) | MIT | [2d964b247876](third-party/2d964b247876.txt) |
| Cargo | [webview2-com 0.38.2](https://crates.io/crates/webview2-com/0.38.2) | MIT | [008f1b11c6d1](third-party/008f1b11c6d1.txt) |
| Cargo | [webview2-com-macros 0.8.1](https://crates.io/crates/webview2-com-macros/0.8.1) | MIT | [008f1b11c6d1](third-party/008f1b11c6d1.txt) |
| Cargo | [webview2-com-sys 0.38.2](https://crates.io/crates/webview2-com-sys/0.38.2) | MIT | [008f1b11c6d1](third-party/008f1b11c6d1.txt) |
| Cargo | [wgpu 30.0.1](https://crates.io/crates/wgpu/30.0.1) | MIT OR Apache-2.0 | [4bf96504d6e8](third-party/4bf96504d6e8.txt), [359c5310b394](third-party/359c5310b394.txt) |
| Cargo | [wgpu-core 30.0.1](https://crates.io/crates/wgpu-core/30.0.1) | MIT OR Apache-2.0 | [4bf96504d6e8](third-party/4bf96504d6e8.txt), [359c5310b394](third-party/359c5310b394.txt) |
| Cargo | [wgpu-core-deps-apple 30.0.1](https://crates.io/crates/wgpu-core-deps-apple/30.0.1) | MIT OR Apache-2.0 | [4bf96504d6e8](third-party/4bf96504d6e8.txt), [359c5310b394](third-party/359c5310b394.txt) |
| Cargo | [wgpu-core-deps-emscripten 30.0.1](https://crates.io/crates/wgpu-core-deps-emscripten/30.0.1) | MIT OR Apache-2.0 | [4bf96504d6e8](third-party/4bf96504d6e8.txt), [359c5310b394](third-party/359c5310b394.txt) |
| Cargo | [wgpu-core-deps-windows-linux-android 30.0.1](https://crates.io/crates/wgpu-core-deps-windows-linux-android/30.0.1) | MIT OR Apache-2.0 | [4bf96504d6e8](third-party/4bf96504d6e8.txt), [359c5310b394](third-party/359c5310b394.txt) |
| Cargo | [wgpu-hal 30.0.1](https://crates.io/crates/wgpu-hal/30.0.1) | MIT OR Apache-2.0 | [4bf96504d6e8](third-party/4bf96504d6e8.txt), [359c5310b394](third-party/359c5310b394.txt) |
| Cargo | [wgpu-naga-bridge 30.0.1](https://crates.io/crates/wgpu-naga-bridge/30.0.1) | MIT OR Apache-2.0 | [4bf96504d6e8](third-party/4bf96504d6e8.txt), [359c5310b394](third-party/359c5310b394.txt) |
| Cargo | [wgpu-types 30.0.1](https://crates.io/crates/wgpu-types/30.0.1) | MIT OR Apache-2.0 | [4bf96504d6e8](third-party/4bf96504d6e8.txt), [359c5310b394](third-party/359c5310b394.txt) |
| Cargo | [winapi 0.3.9](https://crates.io/crates/winapi/0.3.9) | MIT/Apache-2.0 | [6dc0e068dcf3](third-party/6dc0e068dcf3.txt), [2d0114559617](third-party/2d0114559617.txt) |
| Cargo | [winapi-i686-pc-windows-gnu 0.4.0](https://crates.io/crates/winapi-i686-pc-windows-gnu/0.4.0) | MIT/Apache-2.0 | [85ad950cce87](third-party/85ad950cce87.txt) |
| Cargo | [winapi-util 0.1.11](https://crates.io/crates/winapi-util/0.1.11) | Unlicense OR MIT | [65314a6c9668](third-party/65314a6c9668.txt), [739620ea44ad](third-party/739620ea44ad.txt), [ca2abdf69588](third-party/ca2abdf69588.txt) |
| Cargo | [winapi-x86_64-pc-windows-gnu 0.4.0](https://crates.io/crates/winapi-x86_64-pc-windows-gnu/0.4.0) | MIT/Apache-2.0 | [85ad950cce87](third-party/85ad950cce87.txt) |
| Cargo | [window-vibrancy 0.6.0](https://crates.io/crates/window-vibrancy/0.6.0) | Apache-2.0 OR MIT | [954f335b8baf](third-party/954f335b8baf.txt), [b46700117441](third-party/b46700117441.txt), [bb8278137f73](third-party/bb8278137f73.txt) |
| Cargo | [windows 0.61.3](https://crates.io/crates/windows/0.61.3) | MIT OR Apache-2.0 | [783829b43aac](third-party/783829b43aac.txt), [ff82c90f8494](third-party/ff82c90f8494.txt) |
| Cargo | [windows 0.62.2](https://crates.io/crates/windows/0.62.2) | MIT OR Apache-2.0 | [783829b43aac](third-party/783829b43aac.txt), [ff82c90f8494](third-party/ff82c90f8494.txt) |
| Cargo | [windows-collections 0.2.0](https://crates.io/crates/windows-collections/0.2.0) | MIT OR Apache-2.0 | [783829b43aac](third-party/783829b43aac.txt), [ff82c90f8494](third-party/ff82c90f8494.txt) |
| Cargo | [windows-collections 0.3.2](https://crates.io/crates/windows-collections/0.3.2) | MIT OR Apache-2.0 | [783829b43aac](third-party/783829b43aac.txt), [ff82c90f8494](third-party/ff82c90f8494.txt) |
| Cargo | [windows-core 0.61.2](https://crates.io/crates/windows-core/0.61.2) | MIT OR Apache-2.0 | [783829b43aac](third-party/783829b43aac.txt), [ff82c90f8494](third-party/ff82c90f8494.txt) |
| Cargo | [windows-core 0.62.2](https://crates.io/crates/windows-core/0.62.2) | MIT OR Apache-2.0 | [783829b43aac](third-party/783829b43aac.txt), [ff82c90f8494](third-party/ff82c90f8494.txt) |
| Cargo | [windows-future 0.2.1](https://crates.io/crates/windows-future/0.2.1) | MIT OR Apache-2.0 | [783829b43aac](third-party/783829b43aac.txt), [ff82c90f8494](third-party/ff82c90f8494.txt) |
| Cargo | [windows-future 0.3.2](https://crates.io/crates/windows-future/0.3.2) | MIT OR Apache-2.0 | [783829b43aac](third-party/783829b43aac.txt), [ff82c90f8494](third-party/ff82c90f8494.txt) |
| Cargo | [windows-implement 0.60.2](https://crates.io/crates/windows-implement/0.60.2) | MIT OR Apache-2.0 | [783829b43aac](third-party/783829b43aac.txt), [ff82c90f8494](third-party/ff82c90f8494.txt) |
| Cargo | [windows-interface 0.59.3](https://crates.io/crates/windows-interface/0.59.3) | MIT OR Apache-2.0 | [783829b43aac](third-party/783829b43aac.txt), [ff82c90f8494](third-party/ff82c90f8494.txt) |
| Cargo | [windows-link 0.1.3](https://crates.io/crates/windows-link/0.1.3) | MIT OR Apache-2.0 | [783829b43aac](third-party/783829b43aac.txt), [ff82c90f8494](third-party/ff82c90f8494.txt) |
| Cargo | [windows-link 0.101.0](https://crates.io/crates/windows-link/0.101.0) | MIT OR Apache-2.0 | [783829b43aac](third-party/783829b43aac.txt), [ff82c90f8494](third-party/ff82c90f8494.txt) |
| Cargo | [windows-link 0.2.1](https://crates.io/crates/windows-link/0.2.1) | MIT OR Apache-2.0 | [783829b43aac](third-party/783829b43aac.txt), [ff82c90f8494](third-party/ff82c90f8494.txt) |
| Cargo | [windows-numerics 0.2.0](https://crates.io/crates/windows-numerics/0.2.0) | MIT OR Apache-2.0 | [783829b43aac](third-party/783829b43aac.txt), [ff82c90f8494](third-party/ff82c90f8494.txt) |
| Cargo | [windows-numerics 0.3.1](https://crates.io/crates/windows-numerics/0.3.1) | MIT OR Apache-2.0 | [783829b43aac](third-party/783829b43aac.txt), [ff82c90f8494](third-party/ff82c90f8494.txt) |
| Cargo | [windows-result 0.3.4](https://crates.io/crates/windows-result/0.3.4) | MIT OR Apache-2.0 | [783829b43aac](third-party/783829b43aac.txt), [ff82c90f8494](third-party/ff82c90f8494.txt) |
| Cargo | [windows-result 0.4.1](https://crates.io/crates/windows-result/0.4.1) | MIT OR Apache-2.0 | [783829b43aac](third-party/783829b43aac.txt), [ff82c90f8494](third-party/ff82c90f8494.txt) |
| Cargo | [windows-strings 0.4.2](https://crates.io/crates/windows-strings/0.4.2) | MIT OR Apache-2.0 | [783829b43aac](third-party/783829b43aac.txt), [ff82c90f8494](third-party/ff82c90f8494.txt) |
| Cargo | [windows-strings 0.5.1](https://crates.io/crates/windows-strings/0.5.1) | MIT OR Apache-2.0 | [783829b43aac](third-party/783829b43aac.txt), [ff82c90f8494](third-party/ff82c90f8494.txt) |
| Cargo | [windows-sys 0.101.0](https://crates.io/crates/windows-sys/0.101.0) | MIT OR Apache-2.0 | [783829b43aac](third-party/783829b43aac.txt), [ff82c90f8494](third-party/ff82c90f8494.txt) |
| Cargo | [windows-sys 0.45.0](https://crates.io/crates/windows-sys/0.45.0) | MIT OR Apache-2.0 | [783829b43aac](third-party/783829b43aac.txt), [ff82c90f8494](third-party/ff82c90f8494.txt) |
| Cargo | [windows-sys 0.52.0](https://crates.io/crates/windows-sys/0.52.0) | MIT OR Apache-2.0 | [783829b43aac](third-party/783829b43aac.txt), [ff82c90f8494](third-party/ff82c90f8494.txt) |
| Cargo | [windows-sys 0.59.0](https://crates.io/crates/windows-sys/0.59.0) | MIT OR Apache-2.0 | [783829b43aac](third-party/783829b43aac.txt), [ff82c90f8494](third-party/ff82c90f8494.txt) |
| Cargo | [windows-sys 0.61.2](https://crates.io/crates/windows-sys/0.61.2) | MIT OR Apache-2.0 | [783829b43aac](third-party/783829b43aac.txt), [ff82c90f8494](third-party/ff82c90f8494.txt) |
| Cargo | [windows-targets 0.42.2](https://crates.io/crates/windows-targets/0.42.2) | MIT OR Apache-2.0 | [783829b43aac](third-party/783829b43aac.txt), [ff82c90f8494](third-party/ff82c90f8494.txt) |
| Cargo | [windows-targets 0.52.6](https://crates.io/crates/windows-targets/0.52.6) | MIT OR Apache-2.0 | [783829b43aac](third-party/783829b43aac.txt), [ff82c90f8494](third-party/ff82c90f8494.txt) |
| Cargo | [windows-threading 0.1.0](https://crates.io/crates/windows-threading/0.1.0) | MIT OR Apache-2.0 | [783829b43aac](third-party/783829b43aac.txt), [ff82c90f8494](third-party/ff82c90f8494.txt) |
| Cargo | [windows-threading 0.2.1](https://crates.io/crates/windows-threading/0.2.1) | MIT OR Apache-2.0 | [783829b43aac](third-party/783829b43aac.txt), [ff82c90f8494](third-party/ff82c90f8494.txt) |
| Cargo | [windows-version 0.1.7](https://crates.io/crates/windows-version/0.1.7) | MIT OR Apache-2.0 | [783829b43aac](third-party/783829b43aac.txt), [ff82c90f8494](third-party/ff82c90f8494.txt) |
| Cargo | [windows_aarch64_gnullvm 0.42.2](https://crates.io/crates/windows_aarch64_gnullvm/0.42.2) | MIT OR Apache-2.0 | [783829b43aac](third-party/783829b43aac.txt), [ff82c90f8494](third-party/ff82c90f8494.txt) |
| Cargo | [windows_aarch64_gnullvm 0.52.6](https://crates.io/crates/windows_aarch64_gnullvm/0.52.6) | MIT OR Apache-2.0 | [783829b43aac](third-party/783829b43aac.txt), [ff82c90f8494](third-party/ff82c90f8494.txt) |
| Cargo | [windows_aarch64_msvc 0.42.2](https://crates.io/crates/windows_aarch64_msvc/0.42.2) | MIT OR Apache-2.0 | [783829b43aac](third-party/783829b43aac.txt), [ff82c90f8494](third-party/ff82c90f8494.txt) |
| Cargo | [windows_aarch64_msvc 0.52.6](https://crates.io/crates/windows_aarch64_msvc/0.52.6) | MIT OR Apache-2.0 | [783829b43aac](third-party/783829b43aac.txt), [ff82c90f8494](third-party/ff82c90f8494.txt) |
| Cargo | [windows_i686_gnu 0.42.2](https://crates.io/crates/windows_i686_gnu/0.42.2) | MIT OR Apache-2.0 | [783829b43aac](third-party/783829b43aac.txt), [ff82c90f8494](third-party/ff82c90f8494.txt) |
| Cargo | [windows_i686_gnu 0.52.6](https://crates.io/crates/windows_i686_gnu/0.52.6) | MIT OR Apache-2.0 | [783829b43aac](third-party/783829b43aac.txt), [ff82c90f8494](third-party/ff82c90f8494.txt) |
| Cargo | [windows_i686_gnullvm 0.52.6](https://crates.io/crates/windows_i686_gnullvm/0.52.6) | MIT OR Apache-2.0 | [783829b43aac](third-party/783829b43aac.txt), [ff82c90f8494](third-party/ff82c90f8494.txt) |
| Cargo | [windows_i686_msvc 0.42.2](https://crates.io/crates/windows_i686_msvc/0.42.2) | MIT OR Apache-2.0 | [783829b43aac](third-party/783829b43aac.txt), [ff82c90f8494](third-party/ff82c90f8494.txt) |
| Cargo | [windows_i686_msvc 0.52.6](https://crates.io/crates/windows_i686_msvc/0.52.6) | MIT OR Apache-2.0 | [783829b43aac](third-party/783829b43aac.txt), [ff82c90f8494](third-party/ff82c90f8494.txt) |
| Cargo | [windows_x86_64_gnu 0.42.2](https://crates.io/crates/windows_x86_64_gnu/0.42.2) | MIT OR Apache-2.0 | [783829b43aac](third-party/783829b43aac.txt), [ff82c90f8494](third-party/ff82c90f8494.txt) |
| Cargo | [windows_x86_64_gnu 0.52.6](https://crates.io/crates/windows_x86_64_gnu/0.52.6) | MIT OR Apache-2.0 | [783829b43aac](third-party/783829b43aac.txt), [ff82c90f8494](third-party/ff82c90f8494.txt) |
| Cargo | [windows_x86_64_gnullvm 0.42.2](https://crates.io/crates/windows_x86_64_gnullvm/0.42.2) | MIT OR Apache-2.0 | [783829b43aac](third-party/783829b43aac.txt), [ff82c90f8494](third-party/ff82c90f8494.txt) |
| Cargo | [windows_x86_64_gnullvm 0.52.6](https://crates.io/crates/windows_x86_64_gnullvm/0.52.6) | MIT OR Apache-2.0 | [783829b43aac](third-party/783829b43aac.txt), [ff82c90f8494](third-party/ff82c90f8494.txt) |
| Cargo | [windows_x86_64_msvc 0.42.2](https://crates.io/crates/windows_x86_64_msvc/0.42.2) | MIT OR Apache-2.0 | [783829b43aac](third-party/783829b43aac.txt), [ff82c90f8494](third-party/ff82c90f8494.txt) |
| Cargo | [windows_x86_64_msvc 0.52.6](https://crates.io/crates/windows_x86_64_msvc/0.52.6) | MIT OR Apache-2.0 | [783829b43aac](third-party/783829b43aac.txt), [ff82c90f8494](third-party/ff82c90f8494.txt) |
| Cargo | [winit 0.30.13](https://crates.io/crates/winit/0.30.13) | Apache-2.0 | [6dc0e068dcf3](third-party/6dc0e068dcf3.txt) |
| Cargo | [winnow 0.5.40](https://crates.io/crates/winnow/0.5.40) | MIT | [8793aa4141de](third-party/8793aa4141de.txt) |
| Cargo | [winnow 0.7.15](https://crates.io/crates/winnow/0.7.15) | MIT | [8793aa4141de](third-party/8793aa4141de.txt) |
| Cargo | [winnow 1.0.4](https://crates.io/crates/winnow/1.0.4) | MIT | [8793aa4141de](third-party/8793aa4141de.txt) |
| Cargo | [winreg 0.56.0](https://crates.io/crates/winreg/0.56.0) | MIT | [d9ba37d9bbdf](third-party/d9ba37d9bbdf.txt) |
| Cargo | [wit-bindgen 0.46.0](https://crates.io/crates/wit-bindgen/0.46.0) | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | [954f335b8baf](third-party/954f335b8baf.txt), [2f213ec6b135](third-party/2f213ec6b135.txt), [30fefc3a7d6a](third-party/30fefc3a7d6a.txt) |
| Cargo | [write-fonts 0.48.1](https://crates.io/crates/write-fonts/0.48.1) | MIT OR Apache-2.0 | [bfa7ed27d2b0](third-party/bfa7ed27d2b0.txt), [163aebd02543](third-party/163aebd02543.txt) |
| Cargo | [writeable 0.6.4](https://crates.io/crates/writeable/0.6.4) | Unicode-3.0 | [cde87abe221f](third-party/cde87abe221f.txt) |
| Cargo | [wry 0.55.1](https://crates.io/crates/wry/0.55.1) | Apache-2.0 OR MIT | [954f335b8baf](third-party/954f335b8baf.txt), [86eb6a41ef64](third-party/86eb6a41ef64.txt), [26235c41e314](third-party/26235c41e314.txt) |
| Cargo | [x11 2.21.0](https://crates.io/crates/x11/2.21.0) | MIT | [30fefc3a7d6a](third-party/30fefc3a7d6a.txt) |
| Cargo | [x11-dl 2.21.0](https://crates.io/crates/x11-dl/2.21.0) | MIT | [30fefc3a7d6a](third-party/30fefc3a7d6a.txt) |
| Cargo | [x11rb 0.13.2](https://crates.io/crates/x11rb/0.13.2) | MIT OR Apache-2.0 | [283ea6cc2997](third-party/283ea6cc2997.txt), [a0b5ebe9ffb2](third-party/a0b5ebe9ffb2.txt) |
| Cargo | [x11rb-protocol 0.13.2](https://crates.io/crates/x11rb-protocol/0.13.2) | MIT OR Apache-2.0 | [283ea6cc2997](third-party/283ea6cc2997.txt), [a0b5ebe9ffb2](third-party/a0b5ebe9ffb2.txt) |
| Cargo | [xcursor 0.3.11](https://crates.io/crates/xcursor/0.3.11) | MIT | [a946b53db313](third-party/a946b53db313.txt) |
| Cargo | [xkbcommon-dl 0.4.2](https://crates.io/crates/xkbcommon-dl/0.4.2) | MIT | [bddfa77a3498](third-party/bddfa77a3498.txt) |
| Cargo | [xkeysym 0.2.1](https://crates.io/crates/xkeysym/0.2.1) | MIT OR Apache-2.0 OR Zlib | [25b0aac9b4bf](third-party/25b0aac9b4bf.txt), [cfbf6a2ee585](third-party/cfbf6a2ee585.txt), [92cae7c2e9ac](third-party/92cae7c2e9ac.txt) |
| Cargo | [xml-rs 0.8.29](https://crates.io/crates/xml-rs/0.8.29) | MIT | [06250c7066bc](third-party/06250c7066bc.txt) |
| Cargo | [xmlwriter 0.1.0](https://crates.io/crates/xmlwriter/0.1.0) | MIT | [772abf07e583](third-party/772abf07e583.txt) |
| Cargo | [yoke 0.8.4](https://crates.io/crates/yoke/0.8.4) | Unicode-3.0 | [cde87abe221f](third-party/cde87abe221f.txt) |
| Cargo | [yoke-derive 0.8.4](https://crates.io/crates/yoke-derive/0.8.4) | Unicode-3.0 | [cde87abe221f](third-party/cde87abe221f.txt) |
| Cargo | [zbus 5.13.2](https://crates.io/crates/zbus/5.13.2) | MIT | [a0e7d0739e03](third-party/a0e7d0739e03.txt) |
| Cargo | [zbus_macros 5.13.2](https://crates.io/crates/zbus_macros/5.13.2) | MIT | [a0e7d0739e03](third-party/a0e7d0739e03.txt) |
| Cargo | [zbus_names 4.3.1](https://crates.io/crates/zbus_names/4.3.1) | MIT | [a0e7d0739e03](third-party/a0e7d0739e03.txt) |
| Cargo | [zerocopy 0.8.63](https://crates.io/crates/zerocopy/0.8.63) | BSD-2-Clause OR Apache-2.0 OR MIT | [98ed0ad9db8a](third-party/98ed0ad9db8a.txt), [47248d1ec833](third-party/47248d1ec833.txt), [a03d4daa4f46](third-party/a03d4daa4f46.txt) |
| Cargo | [zerocopy-derive 0.8.63](https://crates.io/crates/zerocopy-derive/0.8.63) | BSD-2-Clause OR Apache-2.0 OR MIT | [98ed0ad9db8a](third-party/98ed0ad9db8a.txt), [47248d1ec833](third-party/47248d1ec833.txt), [a03d4daa4f46](third-party/a03d4daa4f46.txt) |
| Cargo | [zerofrom 0.1.8](https://crates.io/crates/zerofrom/0.1.8) | Unicode-3.0 | [cde87abe221f](third-party/cde87abe221f.txt) |
| Cargo | [zerofrom-derive 0.1.8](https://crates.io/crates/zerofrom-derive/0.1.8) | Unicode-3.0 | [cde87abe221f](third-party/cde87abe221f.txt) |
| Cargo | [zerotrie 0.2.5](https://crates.io/crates/zerotrie/0.2.5) | Unicode-3.0 | [cde87abe221f](third-party/cde87abe221f.txt) |
| Cargo | [zerovec 0.11.9](https://crates.io/crates/zerovec/0.11.9) | Unicode-3.0 | [cde87abe221f](third-party/cde87abe221f.txt) |
| Cargo | [zerovec-derive 0.11.7](https://crates.io/crates/zerovec-derive/0.11.7) | Unicode-3.0 | [cde87abe221f](third-party/cde87abe221f.txt) |
| Cargo | [zip 4.6.1](https://crates.io/crates/zip/4.6.1) | MIT | [04dc52136d82](third-party/04dc52136d82.txt) |
| Cargo | [zlib-rs 0.6.8](https://crates.io/crates/zlib-rs/0.6.8) | Zlib | [1a7d409d5142](third-party/1a7d409d5142.txt) |
| Cargo | [zmij 1.0.23](https://crates.io/crates/zmij/1.0.23) | MIT | [30fefc3a7d6a](third-party/30fefc3a7d6a.txt) |
| Cargo | [zvariant 5.9.2](https://crates.io/crates/zvariant/5.9.2) | MIT | [a0e7d0739e03](third-party/a0e7d0739e03.txt) |
| Cargo | [zvariant_derive 5.9.2](https://crates.io/crates/zvariant_derive/5.9.2) | MIT | [a0e7d0739e03](third-party/a0e7d0739e03.txt) |
| Cargo | [zvariant_utils 3.3.0](https://crates.io/crates/zvariant_utils/3.3.0) | MIT | [30fefc3a7d6a](third-party/30fefc3a7d6a.txt) |
| npm | [@tauri-apps/api 2.13.0](https://www.npmjs.com/package/@tauri-apps/api/v/2.13.0) | Apache-2.0 OR MIT | [4bf96504d6e8](third-party/4bf96504d6e8.txt), [89ff9689dcf9](third-party/89ff9689dcf9.txt) |
| npm | [occt-import-js 0.0.23](https://www.npmjs.com/package/occt-import-js/v/0.0.23) | LGPL-2.1 | [6917136fbdd7](third-party/6917136fbdd7.txt) |
| npm | [polygon-clipping 0.15.7](https://www.npmjs.com/package/polygon-clipping/v/0.15.7) | MIT | [85bb3384d5e6](third-party/85bb3384d5e6.txt) |
| npm | [react 19.3.1](https://www.npmjs.com/package/react/v/19.3.1) | MIT | [cf9b17822d1f](third-party/cf9b17822d1f.txt) |
| npm | [react-dom 19.3.1](https://www.npmjs.com/package/react-dom/v/19.3.1) | MIT | [cf9b17822d1f](third-party/cf9b17822d1f.txt) |
| npm | [robust-predicates 3.0.3](https://www.npmjs.com/package/robust-predicates/v/3.0.3) | Unlicense | [79d0fc447160](third-party/79d0fc447160.txt) |
| npm | [scheduler 0.28.0](https://www.npmjs.com/package/scheduler/v/0.28.0) | MIT | [cf9b17822d1f](third-party/cf9b17822d1f.txt) |
| npm | [splaytree 3.2.4](https://www.npmjs.com/package/splaytree/v/3.2.4) | MIT | [b67f61204b35](third-party/b67f61204b35.txt) |
| npm | [three 0.187.0](https://www.npmjs.com/package/three/v/0.187.0) | MIT | [e981c93a41a4](third-party/e981c93a41a4.txt) |
| npm | [three-mesh-bvh 0.10.1](https://www.npmjs.com/package/three-mesh-bvh/v/0.10.1) | MIT | [b106ef6198a9](third-party/b106ef6198a9.txt) |
