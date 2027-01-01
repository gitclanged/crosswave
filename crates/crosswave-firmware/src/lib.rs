//! Reads the XMB background resources out of a `PS3UPDAT.PUP` supplied by the user.
//!
//! The update file is a stack of containers, one module each:
//!
//! | Module | Container | Contains |
//! |---|---|---|
//! | [`pup`] | `SCEUF` update file | `update_files.tar` |
//! | [`tar`] | USTAR | `dev_flash_*` packages |
//! | [`sce`] | encrypted `SCE\0` package | a compressed tar of system files |
//! | [`qrc`] | `QRCC` / `QRCF` resource archive | settings, textures and shader programs |
//!
//! [`extract`] walks the first three and returns one system file. [`mnu`], [`dds`] and [`tga`]
//! parse the members of the resource archive.
//!
//! Everything streams: only the requested file is ever held in memory. All input is treated as
//! hostile, so malformed data produces an error and never a panic or an oversized allocation.
//!
//! ```no_run
//! use std::ops::ControlFlow;
//! use crosswave_firmware::{extract, qrc::Archive};
//!
//! let found = extract::lines_qrc_from_path("PS3UPDAT.PUP", &mut |p| {
//!     println!("{:3.0}%", p.fraction * 100.0);
//!     ControlFlow::Continue(())
//! })?;
//! let archive = Archive::parse(&found.bytes)?;
//! let settings = archive.get("LINE1.mnu");
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

#![forbid(unsafe_code)]

mod bytes;
pub mod dds;
pub mod extract;
pub mod mnu;
pub mod pup;
pub mod qrc;
pub mod sce;
pub mod stream;
pub mod tar;
pub mod tga;
