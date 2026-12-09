//! Texts of the properties and the owner of objects, as the details show them ([`crate::details`]), and the names of
//! their commands.

/// Texts of the properties (own texts of the editor, `crates/opennml-ui/texts/*.txt`).
pub mod ids {
    pub const PROPERTIES: i32 = 99_350;
    /// `%s`: the player slot.
    pub const OWNER_SLOT: i32 = 99_351;
    /// `%s`: the default.
    pub const DEFAULT: i32 = 99_352;
    pub const NO_DEFAULT: i32 = 99_353;
    pub const RESET: i32 = 99_354;
    pub const SET: i32 = 99_355;
    pub const NO_PROPERTIES: i32 = 99_356;
    pub const SAME_TYPE: i32 = 99_357;
    pub const NOT_IN_CATALOG: i32 = 99_358;
    pub const READ_ONLY: i32 = 99_359;
    pub const START_POSITION_OWNER: i32 = 99_360;
    pub const SET_PROPERTY: i32 = 99_361;
    pub const RESET_PROPERTY: i32 = 99_362;
    pub const SET_OWNER: i32 = 99_363;
    pub const VALUE: i32 = 99_364;
    pub const PROPERTY: i32 = 99_365;
    pub const DEFAULT_APPLIES: i32 = 99_366;
}

#[cfg(test)]
mod tests {
    use opennml_rda::GameVersion;
    use opennml_ui::own_texts;

    use super::ids;

    #[test]
    fn every_text_of_the_panel_exists_in_both_languages() {
        for version in [GameVersion::German, GameVersion::English] {
            for id in ids::PROPERTIES..=ids::DEFAULT_APPLIES {
                assert!(own_texts::text(id, version).is_some(), "{id} {version:?}");
            }
        }
    }
}
