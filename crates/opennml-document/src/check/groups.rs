//! The findings of a check grouped for the panel of the check: one group per kind of finding, in the order of
//! [`FindingKind::ALL`]; under a kind one group per object type for the findings about an object with a type, the
//! other findings (an error of the level, a player slot, a script name, a start position) directly under the kind.

use opennml_world::classes::BaseModule;

use super::{Finding, FindingKind};
use crate::command::START_POSITION_GUID;
use crate::document::Document;

/// The findings of one kind. The findings are indices into the slice that was grouped, in its order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KindGroup {
    pub kind: FindingKind,
    /// The findings without object type.
    pub findings: Vec<usize>,
    /// The findings about an object with a type, one group per type: sorted by base module (buildings, units,
    /// trains and multi-part objects, resources, trees, nature, types without known base module last), within one
    /// by type name.
    pub types: Vec<TypeGroup>,
}

impl KindGroup {
    /// Number of findings of the kind.
    pub fn count(&self) -> usize {
        self.findings.len() + self.types.iter().map(|t| t.findings.len()).sum::<usize>()
    }
}

/// The findings of one kind about objects of one type.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TypeGroup {
    /// GUID of the type.
    pub guid: u32,
    /// Name of the type in the project file, else the GUID.
    pub name: String,
    pub findings: Vec<usize>,
}

impl Document {
    /// Groups `findings` (of a check of this state) by kind and object type. Kinds without findings have no group.
    /// The type of a finding is the type of its object; a finding whose object no longer exists has none.
    pub fn group_findings(&self, findings: &[Finding]) -> Vec<KindGroup> {
        let mut groups: Vec<KindGroup> = Vec::new();
        let mut order: Vec<usize> = (0..findings.len()).collect();
        order.sort_by_key(|&index| findings[index].kind.rank());
        for index in order {
            let finding = &findings[index];
            if groups.last().is_none_or(|g| g.kind != finding.kind) {
                groups.push(KindGroup {
                    kind: finding.kind,
                    findings: Vec::new(),
                    types: Vec::new(),
                });
            }
            let group = groups.last_mut().expect("just pushed");
            let guid = finding
                .object
                .and_then(|id| self.object(id))
                .map(|object| object.guid)
                .filter(|&guid| guid != START_POSITION_GUID);
            let Some(guid) = guid else {
                group.findings.push(index);
                continue;
            };
            match group.types.iter_mut().find(|t| t.guid == guid) {
                Some(of_type) => of_type.findings.push(index),
                None => group.types.push(TypeGroup {
                    guid,
                    name: self.type_label(guid),
                    findings: vec![index],
                }),
            }
        }
        for group in &mut groups {
            group.types.sort_by_cached_key(|t| {
                let base = self.type_class(t.guid).and_then(|class| class.base);
                (base_rank(base), t.name.clone(), t.guid)
            });
        }
        groups
    }
}

/// Position of a base module among the type groups of a kind.
fn base_rank(base: Option<BaseModule>) -> u8 {
    match base {
        Some(BaseModule::Building) => 0,
        Some(BaseModule::Walk) => 1,
        Some(BaseModule::Train | BaseModule::MultiPart) => 2,
        Some(BaseModule::Resource) => 3,
        Some(BaseModule::Tree) => 4,
        Some(BaseModule::Natur) => 5,
        None => 6,
    }
}
