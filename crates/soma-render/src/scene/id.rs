use std::num::NonZeroU32;

pub(super) trait Id: Copy + Ord {
    fn from_raw(raw: NonZeroU32) -> Self;
    fn raw(self) -> NonZeroU32;
}

macro_rules! identifiers {
    ($($(#[$attribute:meta])* $name:ident,)*) => {
        $(
            $(#[$attribute])*
            #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
            pub struct $name(NonZeroU32);

            impl $name {
                /// Returns the number of this identifier, which is never 0.
                #[must_use]
                pub fn get(self) -> NonZeroU32 {
                    self.0
                }
            }

            impl Id for $name {
                fn from_raw(raw: NonZeroU32) -> Self {
                    Self(raw)
                }

                fn raw(self) -> NonZeroU32 {
                    self.0
                }
            }
        )*
    };
}

identifiers! {
    /// The identifier of an [`Object`](super::Object) in a [`Scene`](super::Scene).
    ///
    /// The scene counts up from 1 and never assigns a number twice, so an
    /// identifier of a removed object finds nothing.
    ObjectId,
    /// The identifier of an [`Instance`](super::Instance) in a [`Scene`](super::Scene).
    ///
    /// The scene counts up from 1 and never assigns a number twice, so an
    /// identifier of a removed instance finds nothing.
    InstanceId,
    /// The identifier of a [`Material`](super::Material) in a [`Scene`](super::Scene).
    ///
    /// The scene counts up from 1 and never assigns a number twice, so an
    /// identifier of a removed material finds nothing.
    MaterialId,
    /// The identifier of a [`Light`](super::Light) in a [`Scene`](super::Scene).
    ///
    /// The scene counts up from 1 and never assigns a number twice, so an
    /// identifier of a removed light finds nothing.
    LightId,
    /// The identifier of a [`Camera`](super::Camera) in a [`Scene`](super::Scene).
    ///
    /// The scene counts up from 1 and never assigns a number twice, so an
    /// identifier of a removed camera finds nothing.
    CameraId,
}
