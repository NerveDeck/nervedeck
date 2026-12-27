//! What there is to read about using NerveDeck. It is in the program, so it can be read without a network.

use gpui_kit::component::text::TextView;

use crate::parts;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Legal {
    License,
    Privacy,
    Notices,
}

impl Legal {
    pub const ALL: [Self; 3] = [Self::License, Self::Privacy, Self::Notices];

    pub fn name(self) -> &'static str {
        match self {
            Self::License => "License",
            Self::Privacy => "Privacy",
            Self::Notices => "Third-party notices",
        }
    }

    /// What it is known by.
    pub fn id(self) -> &'static str {
        match self {
            Self::License => "license",
            Self::Privacy => "privacy",
            Self::Notices => "notices",
        }
    }

    pub fn text(self) -> TextView {
        let text = match self {
            Self::License => include_str!("../../../app/src/legal/terms.md"),
            Self::Privacy => include_str!("../../../app/src/legal/privacy.md"),
            Self::Notices => include_str!("../../../THIRD_PARTY_NOTICES.md"),
        };
        parts::written(self.id(), text.into())
    }
}
