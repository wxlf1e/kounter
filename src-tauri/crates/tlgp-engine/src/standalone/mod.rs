//! Native Rust Standalone TLGP Engine (port of `tlgp_standalone_engine.py`).
//!
//! Zero external Python / Pillow / python-docx dependency:
//! - `ordering`: Reading-Order XY-Cut tree recalculation (1:1 with `tlgpOrdering.ts`)
//! - `renderer`: Native red-box + anti-aliased rounded pill-badge PNG renderer
//! - `scaffold`: Workspace clamping, cut-line slicing, sub-component cropping, `spec.json` & `mapping.json`
//! - `docx_compiler`: Native OOXML `.docx` compiler matching Viettel OA TLGP 2 formatting

pub mod docx_compiler;
pub mod ordering;
pub mod renderer;
pub mod scaffold;
