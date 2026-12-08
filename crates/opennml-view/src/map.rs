//! Map view of a level: [`MapView`] holds scene, renderer, overlay font, the game camera and the free camera
//! (`camera`, `free`), optionally the simulation (`sim`), and draws the frame (`view_params`, `render_world`,
//! `draw_overlay`). Loading runs in steps via [`MapLoad`]: `read` (level path), `open` ([`MapSource`], also random
//! maps) or `from_scene` (a scene built elsewhere, without a simulation), then `MapView::build`. Without a
//! simulation the map shows the objects of the scene (`.wld`). The type lives in `opennml_client`, whose match
//! (`GameSession`) uses it too.

pub use opennml_client::game::map::{MapLoad, MapSource, MapView};
pub use opennml_client::game::options::ViewOptions;
