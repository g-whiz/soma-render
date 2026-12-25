use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashSet};

use openusd::sdf::Path;
use openusd::usd::{Attribute, ResolveInfoSource, TimeCode};

use crate::diagnostic::DiagnosticKind;
use crate::problem::Attempt;
use crate::walk::{Reader, path_in_prototype};

pub(crate) struct ReadTime {
    code: Option<TimeCode>,
    without_default: RefCell<BTreeMap<Path, BTreeSet<String>>>,
}

#[derive(Default)]
pub(crate) struct ReportedAttributes(HashSet<(Path, String)>);

impl ReadTime {
    pub(crate) fn new(code: Option<TimeCode>) -> Self {
        Self {
            code,
            without_default: RefCell::default(),
        }
    }

    pub(crate) fn code(&self) -> Option<TimeCode> {
        self.code
    }

    pub(crate) fn misses_samples(&self, attribute: &Attribute) -> Attempt<bool> {
        Ok(self.code.is_none()
            && attribute.num_time_samples()? > 0
            && attribute.resolve_info_at(None)?.source() != ResolveInfoSource::Default)
    }

    pub(crate) fn note_missed_samples(&self, attribute: &Attribute) -> Attempt<()> {
        if !self.misses_samples(attribute)? {
            return Ok(());
        }
        self.without_default
            .borrow_mut()
            .entry(attribute.path().prim_path())
            .or_default()
            .insert(attribute.name().to_owned());
        Ok(())
    }
}

impl Reader<'_> {
    pub(crate) fn report_missed_samples(&mut self) -> Attempt<()> {
        for (path, names) in self.time.without_default.take() {
            let key = path_in_prototype(&self.stage.prim(&path)?)?;
            let names: Vec<String> = names
                .into_iter()
                .filter(|name| {
                    self.reported_attributes
                        .0
                        .insert((key.clone(), name.clone()))
                })
                .collect();
            if names.is_empty() {
                continue;
            }
            let message = format!(
                "these attributes have only time samples, so at the default time they are read as if they were not set, and the option time can select another time: {}",
                names.join(", ")
            );
            self.report(&path, DiagnosticKind::NoDefaultValue, message);
        }
        Ok(())
    }
}
