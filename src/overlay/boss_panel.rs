//! The checks list from `[boss] data_file` (e.g. data/engus/2v2_dlc_checks.json),
//! loaded once at startup. The checks menu (checks_menu.rs) draws it.

use std::path::Path;

use crate::overlay::{
    config::RuntimeConfig,
    data::{BossRegions, RegionData, load_localized_boss_data},
};

pub struct BossPanel {
    regions: BossRegions,
}

impl BossPanel {
    pub fn load(dll_directory: &Path, config: Option<&RuntimeConfig>) -> Self {
        let language = config
            .map(|config| config.common.language.trim())
            .filter(|language| !language.is_empty())
            .unwrap_or("engus");
        let data_file = config
            .map(|config| config.boss.data_file.trim())
            .filter(|file| !file.is_empty())
            .unwrap_or("bosses.json");
        Self {
            regions: load_localized_boss_data(dll_directory, language, data_file)
                .unwrap_or_default(),
        }
    }

    pub fn flag_ids(&self) -> Vec<i32> {
        self.regions
            .iter()
            .flat_map(|region| region.bosses.iter().map(|boss| boss.flag_id))
            .collect()
    }

    /// The checks list, region by region (drawn by overlay/checks_menu.rs).
    pub fn regions(&self) -> &[RegionData] {
        &self.regions
    }
}

#[cfg(test)]
mod tests {
    use super::BossPanel;
    use crate::overlay::data::{BossEntry, RegionData};

    #[test]
    fn collects_flags_from_all_regions() {
        let panel = BossPanel {
            regions: vec![RegionData {
                region_name: "Test".to_string(),
                regions: vec![],
                bosses: vec![BossEntry {
                    boss: "Boss".to_string(),
                    place: String::new(),
                    flag_id: 123,
                    remembrance: None,
                }],
            }],
        };
        assert_eq!(panel.flag_ids(), [123]);
    }
}