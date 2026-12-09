//! Owners of objects (`OBJ_COLOR`): the player slots of a level and neutral, as the simulation numbers them
//! ([`opennml_sim::id`]).

use std::ops::RangeInclusive;

use opennml_sim::id::{NEUTRAL_SLOT, PLAYER_SLOTS};

/// The last player slot.
pub const LAST_SLOT: i32 = PLAYER_SLOTS as i32 - 1;

/// The player slots of a level: 0 to [`LAST_SLOT`]. A start position belongs to one of them.
pub const SLOTS: RangeInclusive<i32> = 0..=LAST_SLOT;

/// Owner value for "no player" (`OBJ_COLOR 8`).
pub const NEUTRAL: i32 = NEUTRAL_SLOT as i32;

/// Every owner an object can have: the player slots and [`NEUTRAL`].
pub const OWNERS: RangeInclusive<i32> = 0..=NEUTRAL;
