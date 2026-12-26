use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashSet};

use openusd::sdf::Path;
use openusd::usd::{Attribute, TimeCode};
use openusd::vt::ValueKind;

use crate::diagnostic::DiagnosticKind;
use crate::problem::Attempt;
use crate::text::name_list;
use crate::walk::{Reader, path_in_prototype};

pub(crate) struct ReadTime {
    code: Option<TimeCode>,
    without_default: RefCell<BTreeMap<Path, BTreeSet<String>>>,
}

#[derive(Default)]
pub(crate) struct ReportedAttributes(HashSet<(Path, String)>);

#[derive(PartialEq, Eq)]
enum Opinions {
    Nothing,
    Default,
    OnlySamples,
}

impl Opinions {
    fn of(attribute: &Attribute) -> Attempt<Self> {
        for site in attribute.property_stack()? {
            let layer = site.layer.try_borrow().map_err(openusd::Error::from)?;
            let default = layer.data().field_kind(&site.path, "default");
            match default.map_err(openusd::Error::from)? {
                None => {}
                Some(ValueKind::ValueBlock | ValueKind::None) => break,
                Some(_) => return Ok(Self::Default),
            }
        }
        if attribute.num_time_samples()? > 0 {
            return Ok(Self::OnlySamples);
        }
        Ok(Self::Nothing)
    }
}

pub(crate) fn has_value(attribute: &Attribute) -> Attempt<bool> {
    Ok(Opinions::of(attribute)? != Opinions::Nothing)
}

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
        Ok(self.code.is_none() && Opinions::of(attribute)? == Opinions::OnlySamples)
    }

    pub(crate) fn note_missed_samples(&self, attribute: &Attribute) {
        self.without_default
            .borrow_mut()
            .entry(attribute.path().prim_path())
            .or_default()
            .insert(attribute.name().to_owned());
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
                name_list(&names)
            );
            self.report(&path, DiagnosticKind::NoDefaultValue, message);
        }
        Ok(())
    }
}
