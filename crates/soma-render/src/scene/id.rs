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
    ///
    /// It is valid only in the scene that assigned it, and in a clone of that
    /// scene when the object existed at the time of the clone. Another scene can
    /// find a different object under the same number.
    ObjectId,
    /// The identifier of an [`Instance`](super::Instance) in a [`Scene`](super::Scene).
    ///
    /// The scene counts up from 1 and never assigns a number twice, so an
    /// identifier of a removed instance finds nothing.
    ///
    /// It is valid only in the scene that assigned it, and in a clone of that
    /// scene when the instance existed at the time of the clone. Another scene can
    /// find a different instance under the same number.
    InstanceId,
    /// The identifier of a [`Material`](super::Material) in a [`Scene`](super::Scene).
    ///
    /// The scene counts up from 1 and never assigns a number twice, so an
    /// identifier of a removed material finds nothing.
    ///
    /// It is valid only in the scene that assigned it, and in a clone of that
    /// scene when the material existed at the time of the clone. Another scene can
    /// find a different material under the same number.
    MaterialId,
    /// The identifier of a [`Light`](super::Light) in a [`Scene`](super::Scene).
    ///
    /// The scene counts up from 1 and never assigns a number twice, so an
    /// identifier of a removed light finds nothing.
    ///
    /// It is valid only in the scene that assigned it, and in a clone of that
    /// scene when the light existed at the time of the clone. Another scene can
    /// find a different light under the same number.
    LightId,
    /// The identifier of a [`Camera`](super::Camera) in a [`Scene`](super::Scene).
    ///
    /// The scene counts up from 1 and never assigns a number twice, so an
    /// identifier of a removed camera finds nothing.
    ///
    /// It is valid only in the scene that assigned it, and in a clone of that
    /// scene when the camera existed at the time of the clone. Another scene can
    /// find a different camera under the same number.
    CameraId,
}
