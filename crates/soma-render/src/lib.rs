//! An extensible path tracer in Rust and Slang.
//!
//! # Features
//!
//! This crate has no Cargo features.

/// The version of this crate, in Semantic Versioning form.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

#[cfg(test)]
mod tests {
    use super::VERSION;

    #[test]
    fn version_starts_with_three_numeric_components() {
        let core = VERSION.split(['-', '+']).next().unwrap();
        let components: Vec<&str> = core.split('.').collect();

        assert_eq!(components.len(), 3, "{VERSION}");
        for component in components {
            assert!(component.parse::<u64>().is_ok(), "{VERSION}");
        }
    }
}
