use std::collections::HashSet;
use std::path::Path as FilePath;

use openusd::pcp::CompositionDiagnostic;
use openusd::sdf::Path;

use crate::diagnostic::{Diagnostic, DiagnosticKind};
use crate::problem::Attempt;
use crate::text::first_lines;
use crate::walk::Reader;

#[derive(Default)]
struct MaterialXFiles {
    sites: HashSet<(String, Path)>,
    has_sublayer: bool,
}

impl Reader<'_> {
    pub(crate) fn report_composition(&mut self) {
        let mut material_files = MaterialXFiles::default();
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
            let diagnostic = self.describe(&problem);
            self.diagnostics.push(diagnostic);
        }
        for (material, user) in std::mem::take(&mut self.missing_materials) {
            if self
                .comes_from_materialx(&material, &material_files)
                .unwrap_or(false)
            {
                continue;
            }
            let message = format!(
                "the bound material <{material}> does not exist, so the default material replaces it"
            );
            self.diagnostics
                .push(Diagnostic::new(DiagnosticKind::InvalidData, message).at_prim(user.as_str()));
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

    fn describe(&self, problem: &CompositionDiagnostic) -> Diagnostic {
        match problem {
            CompositionDiagnostic::UnresolvedLayer {
                asset_path,
                introduced_by,
                site_path,
                ..
            } => self
                .unresolved(asset_path, introduced_by)
                .at_prim(site_path.as_str()),
            CompositionDiagnostic::UnresolvedSublayer {
                asset_path,
                introduced_by,
            } => self.unresolved(asset_path, introduced_by),
            CompositionDiagnostic::MalformedLayer {
                asset_path,
                reason,
                site_path,
                ..
            } => malformed(asset_path, reason).at_prim(site_path.as_str()),
            CompositionDiagnostic::MalformedSublayer {
                asset_path, reason, ..
            } => malformed(asset_path, reason),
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

    fn unresolved(&self, asset_path: &str, layer: &str) -> Diagnostic {
        let diagnostic = match self.assets.refusal_of(asset_path, layer) {
            Some(refusal) => Diagnostic::new(
                DiagnosticKind::AssetRefused,
                format!("the layer {asset_path} is refused: {}", refusal.reason()),
            ),
            None => Diagnostic::new(
                DiagnosticKind::MissingAsset,
                format!("the layer {asset_path} does not exist"),
            ),
        };
        diagnostic.in_file(layer)
    }
}

fn composition(problem: &CompositionDiagnostic) -> Diagnostic {
    Diagnostic::new(
        DiagnosticKind::Composition,
        first_lines(&problem.to_string()),
    )
}

fn malformed(asset_path: &str, reason: &str) -> Diagnostic {
    if is_materialx(asset_path) {
        Diagnostic::new(
            DiagnosticKind::Unsupported,
            "the materials of the file are left out, because MaterialX files are not supported",
        )
    } else {
        Diagnostic::new(DiagnosticKind::MalformedLayer, first_lines(reason))
    }
    .in_file(asset_path)
}

fn is_materialx(asset_path: &str) -> bool {
    FilePath::new(asset_path)
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("mtlx"))
}
