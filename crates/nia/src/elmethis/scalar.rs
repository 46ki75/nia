use std::sync::LazyLock;

use regex_lite::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Number;

// JSON Schema constrains numeric values, not their spelling. Preserve native
// integers and check the fractional part before converting decimal literals.
pub(super) fn integer(number: Number) -> Result<u64, &'static str> {
    if let Some(n) = number.as_u64() {
        return Ok(n);
    }
    match number.as_f64() {
        Some(n) if n.fract() == 0.0 && (0.0..u64::MAX as f64).contains(&n) => Ok(n as u64),
        _ => Err("expected a nonnegative integer"),
    }
}

macro_rules! scalar {
    ($(#[$doc:meta])* $name:ident($base:ty), $wire:literal, |$value:ident| $valid:expr) => {
        $(#[$doc])*
        #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
        #[serde(try_from = $wire)]
        pub struct $name($base);

        impl TryFrom<$base> for $name {
            type Error = &'static str;
            fn try_from($value: $base) -> Result<Self, Self::Error> {
                if $valid { Ok(Self($value)) } else { Err(concat!("invalid ", stringify!($name))) }
            }
        }

        impl AsRef<$base> for $name {
            fn as_ref(&self) -> &$base { &self.0 }
        }
    };
}

scalar!(
    /// A string containing at least one character.
    NonEmptyString(String),
    "String",
    |s| !s.is_empty()
);
scalar!(
    /// A finite, positive ratio or step size.
    PositiveNumber(f64),
    "f64",
    |n| n.is_finite() && n > 0.0
);
scalar!(
    /// A positive image, video, or frame dimension within the catalog limit.
    Dimension(u64),
    "Number",
    |n| (1..=super::DIMENSION_MAX).contains(&n)
);
scalar!(
    /// A color accepted by the catalog's CSS pattern.
    CssColor(String),
    "String",
    |s| COLOR.is_match(&s)
);

impl TryFrom<Number> for Dimension {
    type Error = &'static str;
    fn try_from(value: Number) -> Result<Self, Self::Error> {
        Self::try_from(integer(value)?)
    }
}

static COLOR: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(super::COLOR_PATTERN).expect("catalog color pattern"));
