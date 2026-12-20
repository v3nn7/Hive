// SPDX-License-Identifier: MPL-2.0
//! Delta updates for packaged builds: a patch between the app folder of two releases and the watchdog that applies
//! it after the app quit. `hive-delta` writes a patch at release time (`create`), `hive-updater` applies one to an
//! installed folder and starts the app again (`apply`, `wait`). The format is in `port/notes.md` ("Delta updates").

pub mod apply;
pub mod create;
pub mod format;
pub mod wait;

pub use apply::{Report, apply};
pub use create::{create_patch, read_build};
pub use format::{Build, Entry, Kind, Manifest, Patch};
