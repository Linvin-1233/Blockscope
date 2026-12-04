//! Cost-attribution diagnostics: where a scene's interactive cost lives.
//!
//! This module is compiled only with the `diagnostics` cargo feature, so a
//! normal build of `blockscope-render` exposes the same public API it always
//! has. It reads production internals through `pub(crate)`: a diagnostic needs
//! to observe production state, and that does not make those internals a stable
//! external contract.
//!
//! Spec: `tasks/cost-attribution-diagnostic-spec.md`.
//! Plan: `tasks/cost-attribution-diagnostic-plan.md`.

mod attribution;
mod coverage;
mod grid;

pub use attribution::{Cell, FACE_GROUP_COUNT, QuadSlot, attribute};
pub use coverage::{Coverage, CoverageOptions, DepthPrecision, ray_box_interval};
pub use grid::{FLAG_CUTOUT, FLAG_NON_AIR, FLAG_OPAQUE, FLAG_TRANSLUCENT, Grid};
