use std::collections::{HashMap, HashSet};
use std::path::Path as FilePath;
use std::rc::Rc;

use openusd::pcp::CompositionDiagnostic;
use openusd::sdf::Path;

use crate::diagnostic::{Diagnostic, DiagnosticKind};
use crate::problem::{Attempt, Problem};
use crate::resolver::Unopened;
use crate::text::{Short, first_lines};
use crate::walk::Reader;

type Failures = HashMap<(String, String), Option<Rc<Unopened>>>;

#[derive(Default)]
struct MaterialXFiles {
    sites: HashSet<(String, Path)>,
    has_sublayer: bool,
}

impl Reader<'_> {
    pub(crate) fn report_composition(&mut self) {
        let mut material_files = MaterialXFiles::default();
        let mut failures = Failures::new();
        for problem in self.stage.composition_errors() {
            match &problem {
                CompositionDiagnostic::MalformedLayer {
                    asset_path,
                    introduced_by,
                    site_path,
                    ..
                } if is_materialx(asset_path) => {
                    let site = (introduced_by.clone(), site_path.strip_variant_selections());
                    material_files.sites.insert(site);
                }
                CompositionDiagnostic::MalformedSublayer { asset_path, .. }
                    if is_materialx(asset_path) =>
                {
                    material_files.has_sublayer = true;
                }
                _ => {}
            }
            let diagnostic = self.describe(&problem, &mut failures);
            self.diagnostics.push(diagnostic);
        }
        for (material, user) in self.materials.take_missing() {
            if self
                .comes_from_materialx(&material, &material_files)
                .unwrap_or(false)
            {
                continue;
            }
            let message = format!(
                "the bound material <{}> does not exist, so the default material replaces it",
                Short(material.as_str())
            );
            self.report(&user, DiagnosticKind::InvalidData, message);
        }
    }

    fn comes_from_materialx(&self, material: &Path, files: &MaterialXFiles) -> Attempt<bool> {
        if files.has_sublayer {
            return Ok(true);
        }
        if files.sites.is_empty() {
            return Ok(false);
        }
        for ancestor in material.ancestors_below_root() {
            for spec in self.stage.prim(&ancestor)?.prim_stack()? {
                let site = (
                    spec.layer.identifier().to_owned(),
                    spec.path.strip_variant_selections(),
                );
                if files.sites.contains(&site) {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }

    fn describe(&self, problem: &CompositionDiagnostic, failures: &mut Failures) -> Diagnostic {
        match problem {
            CompositionDiagnostic::UnresolvedLayer {
                asset_path,
                introduced_by,
                site_path,
                ..
            } => self
                .unresolved(asset_path, introduced_by, failures)
                .at_prim(site_path.as_str()),
            CompositionDiagnostic::UnresolvedSublayer {
                asset_path,
                introduced_by,
            } => self.unresolved(asset_path, introduced_by, failures),
            CompositionDiagnostic::MalformedLayer {
                asset_path,
                introduced_by,
                reason,
                site_path,
                ..
            } => self
                .malformed(asset_path, introduced_by, reason, failures)
                .at_prim(site_path.as_str()),
            CompositionDiagnostic::MalformedSublayer {
                asset_path,
                introduced_by,
                reason,
            } => self.malformed(asset_path, introduced_by, reason, failures),
            CompositionDiagnostic::ArcCycle(cycle) => Diagnostic::new(
                DiagnosticKind::Composition,
                "the composition of the prim has a cycle or too many levels, so one reference, payload, inherit, or other arc is ignored",
            )
            .in_file(&cycle.root_layer)
            .at_prim(cycle.composing.as_str()),
            CompositionDiagnostic::InvalidPrimPath { site_path, .. }
            | CompositionDiagnostic::InvalidVariantSelection { site_path, .. }
            | CompositionDiagnostic::UnresolvedPrimPath { site_path, .. }
            | CompositionDiagnostic::UnresolvedDefaultPrim { site_path, .. }
            | CompositionDiagnostic::InvalidExpression { site_path, .. } => {
                composition(problem).at_prim(site_path.as_str())
            }
            other => composition(other),
        }
    }

    fn unresolved(&self, asset_path: &str, layer: &str, failures: &mut Failures) -> Diagnostic {
        let cause = self.failure_of(asset_path, layer, failures);
        Self::unopened(
            asset_path,
            layer,
            cause.as_deref().unwrap_or(&Unopened::Missing),
        )
    }

    fn unopened(asset_path: &str, layer: &str, cause: &Unopened) -> Diagnostic {
        let Problem { kind, message } = Problem::unopened("layer", asset_path, cause);
        Diagnostic::new(kind, message).in_file(layer)
    }

    fn malformed(
        &self,
        asset_path: &str,
        layer: &str,
        reason: &str,
        failures: &mut Failures,
    ) -> Diagnostic {
        if is_materialx(asset_path) {
            let message =
                "the materials of the file are left out, because MaterialX files are not supported";
            return Diagnostic::new(DiagnosticKind::Unsupported, message).in_file(asset_path);
        }
        if let Some(cause) = self.failure_of(asset_path, layer, failures)
            && !matches!(*cause, Unopened::Missing)
        {
            return Self::unopened(asset_path, layer, &cause);
        }
        Diagnostic::new(DiagnosticKind::MalformedLayer, first_lines(reason)).in_file(asset_path)
    }

    fn failure_of(
        &self,
        asset_path: &str,
        layer: &str,
        failures: &mut Failures,
    ) -> Option<Rc<Unopened>> {
        failures
            .entry((asset_path.to_owned(), layer.to_owned()))
            .or_insert_with(|| {
                let layer = self.stage.layer(layer).ok()??;
                let identifier = layer.absolute_path(asset_path).ok()?;
                self.assets.failure_of(&identifier).map(Rc::new)
            })
            .clone()
    }
}

fn composition(problem: &CompositionDiagnostic) -> Diagnostic {
    Diagnostic::new(
        DiagnosticKind::Composition,
        first_lines(&problem.to_string()),
    )
}

fn is_materialx(asset_path: &str) -> bool {
    FilePath::new(asset_path)
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("mtlx"))
}
