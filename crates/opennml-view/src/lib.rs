//! Views of the game data shared by the viewer and the editor: the map view of a level ([`map`]) with the game
//! camera and the free camera ([`camera`]), mouse picking ([`pick`]), the gizmo that moves and turns a selection
//! ([`gizmo`]), and the asset browsers for models ([`browser`]) and effects ([`effect_browser`]); [`state`] converts
//! counts for the state snapshot; [`egui_layer`] binds egui to window and GPU.
//!
//! The map view, its cameras and target searches are the same as in the game and live in `opennml_client`; the
//! modules here re-export them next to what only the tools need. Nothing here depends on the debug windows or on
//! the special modes of the control channel of a program.

pub mod browser;
pub mod camera;
pub mod effect_browser;
pub mod egui_layer;
pub mod gizmo;
pub mod map;
pub mod pick;
pub mod state;
