use crate::problem::Failure;

/// The largest amounts that a read may use.
///
/// The limits stop a small file from filling the memory of the process, which
/// a file can do on purpose or by mistake. A value equal to its limit is
/// allowed. Start from [`Limits::default`] and change the fields that a scene
/// needs, because no limit can be switched off.
///
/// The documentation of the fields uses these terms of USD:
///
/// - A *prim* is one element in the tree of a scene.
/// - A *point instancer* is a prim that draws many copies of other prims, its
///   *prototypes*.
/// - A *node graph* is a group of connected shaders in a material.
///
/// These limits do not cover the memory that the USD library uses while it
/// parses one file. An application that reads files it does not trust also has
/// to limit the memory of its process.
///
/// # Examples
///
/// ```
/// use soma_render_usd::Limits;
///
/// let mut limits = Limits::default();
/// limits.max_prims = 1000;
/// assert_eq!(limits.max_depth, 256);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
#[expect(
    clippy::struct_field_names,
    reason = "each name has to say on its own that it is a maximum"
)]
pub struct Limits {
    /// The size of one file. The default is 4 GiB.
    pub max_file_bytes: u64,
    /// The size of all the files that the reader opens, where each file counts
    /// once. A file inside a `.usdz` package counts in addition to the package,
    /// because the reader copies it. The default is 16 GiB.
    pub max_total_file_bytes: u64,
    /// The size of the arrays and the images of the resulting scene, and of the
    /// texts in its materials, which include the names of the materials, the
    /// nodes, and the images. The default is 8 GiB.
    pub max_scene_bytes: u64,
    /// The number of prims that the reader visits. The default is 10,000,000.
    pub max_prims: u32,
    /// The number of instances of the resulting scene. The number of instances
    /// that the reader prepares for the prototypes of point instancers has the
    /// same limit. Each copy of a point instancer that the scene does not hide
    /// counts at least once, even if its prototype is empty. The default is
    /// 10,000,000.
    pub max_instances: u32,
    /// The number of prims, of point instancers, or of connections between
    /// node graphs that are nested in each other. The default is 256. A much
    /// larger value can exhaust the stack of the thread.
    pub max_depth: u32,
    /// The number of diagnostics that the reader keeps. The read continues
    /// after this limit, and only counts further diagnostics. The default is
    /// 1000.
    pub max_diagnostics: u32,
}

impl Default for Limits {
    fn default() -> Self {
        const GIB: u64 = 1 << 30;
        Self {
            max_file_bytes: 4 * GIB,
            max_total_file_bytes: 16 * GIB,
            max_scene_bytes: 8 * GIB,
            max_prims: 10_000_000,
            max_instances: 10_000_000,
            max_depth: 256,
            max_diagnostics: 1000,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct LimitExceeded {
    name: &'static str,
    limit: u64,
}

impl LimitExceeded {
    pub(crate) fn describe(self) -> String {
        format!(
            "the scene exceeds the limit {} of {}",
            self.name, self.limit
        )
    }
}

#[derive(Debug)]
pub(crate) struct Counter {
    name: &'static str,
    limit: u64,
    used: u64,
}

impl Counter {
    pub(crate) fn new(name: &'static str, limit: impl Into<u64>) -> Self {
        Self {
            name,
            limit: limit.into(),
            used: 0,
        }
    }

    pub(crate) fn check(&self, amount: u64) -> Result<u64, LimitExceeded> {
        self.used
            .checked_add(amount)
            .filter(|&total| total <= self.limit)
            .ok_or(LimitExceeded {
                name: self.name,
                limit: self.limit,
            })
    }

    pub(crate) fn add(&mut self, amount: u64) -> Result<(), LimitExceeded> {
        self.used = self.check(amount)?;
        Ok(())
    }
}

pub(crate) fn count(length: usize) -> u64 {
    u64::try_from(length).unwrap_or(u64::MAX)
}

impl From<LimitExceeded> for Failure {
    fn from(exceeded: LimitExceeded) -> Self {
        Self::Limit(exceeded)
    }
}

#[cfg(test)]
mod tests {
    use super::Counter;

    #[test]
    fn add_accepts_the_limit_and_rejects_more() {
        let mut counter = Counter::new("max_prims", 3_u32);
        assert!(counter.add(2).is_ok());
        assert!(counter.add(1).is_ok());
        assert!(counter.add(1).is_err());
        assert!(counter.add(u64::MAX).is_err());
        assert!(counter.add(0).is_ok());
    }
}
