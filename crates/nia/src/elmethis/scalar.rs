use std::sync::LazyLock;

use regex_lite::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Number;

pub(super) struct Integer(pub u64);

impl<'de> Deserialize<'de> for Integer {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let raw = crate::wire::Json::deserialize(d)?;
        let token = raw.number().map_err(serde::de::Error::custom)?;
        integer(token).map(Self).map_err(serde::de::Error::custom)
    }
}

impl TryFrom<Number> for Integer {
    type Error = &'static str;
    fn try_from(value: Number) -> Result<Self, Self::Error> {
        integer(&value.to_string()).map(Self)
    }
}

// Normalize a JSON number without rounding through f64. Once trailing zeros
// are removed, a negative power of ten always means a fraction.
fn integer(number: &str) -> Result<u64, &'static str> {
    const INVALID: &str = "expected a nonnegative integer";
    if let Ok(n) = number.parse::<u64>() {
        return Ok(n);
    }
    let (mantissa, exponent) = match number.split_once(['e', 'E']) {
        Some((m, e)) => (m, e.parse::<i64>().map_err(|_| INVALID)?),
        None => (number, 0),
    };
    let point = mantissa.find('.').unwrap_or(mantissa.len());
    let digits = mantissa.replace('.', "");
    let coefficient = digits.trim_end_matches('0');
    let power = exponent
        .checked_add(point as i64 - coefficient.len() as i64)
        .and_then(|p| u32::try_from(p).ok())
        .ok_or(INVALID)?;
    let n = coefficient.parse::<u64>().map_err(|_| INVALID)?;
    n.checked_mul(10_u64.checked_pow(power).ok_or(INVALID)?)
        .ok_or(INVALID)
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
    "crate::wire::Real",
    |n| n.is_finite() && n > 0.0
);
scalar!(
    /// A positive image, video, or frame dimension within the catalog limit.
    Dimension(u64),
    "Integer",
    |n| (1..=super::DIMENSION_MAX).contains(&n)
);
scalar!(
    /// A color accepted by the catalog's CSS pattern.
    CssColor(String),
    "String",
    |s| COLOR.is_match(&s)
);

impl TryFrom<crate::wire::Real> for PositiveNumber {
    type Error = &'static str;
    fn try_from(value: crate::wire::Real) -> Result<Self, Self::Error> {
        Self::try_from(value.0)
    }
}

impl TryFrom<Integer> for Dimension {
    type Error = &'static str;
    fn try_from(value: Integer) -> Result<Self, Self::Error> {
        Self::try_from(value.0)
    }
}

impl TryFrom<Number> for Dimension {
    type Error = &'static str;
    fn try_from(value: Number) -> Result<Self, Self::Error> {
        Self::try_from(Integer::try_from(value)?)
    }
}

static COLOR: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(super::COLOR_PATTERN).expect("catalog color pattern"));
