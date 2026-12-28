//! The one theme: what the human chose for every page and terminal, light or dark and in whose
//! colours, and what terminals look like.

mod colours;

use serde::{Deserialize, Serialize};

use crate::ids::TerminalId;
use crate::shells::TuiTheme;

pub use colours::Colours;

/// What the human chose, the same on every device: light, dark, or each device's own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    System,
    Light,
    Dark,
}

impl Theme {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Light => "light",
            Self::Dark => "dark",
        }
    }

    /// The theme `text` names, as a row records it.
    pub fn parse(text: &str) -> Option<Self> {
        [Self::System, Self::Light, Self::Dark]
            .into_iter()
            .find(|theme| theme.as_str() == text)
    }

    /// The look it holds terminals to; none under `System`, where they take the look of the page in
    /// use.
    pub fn look(self) -> Option<TuiTheme> {
        match self {
            Self::System => None,
            Self::Light => Some(TuiTheme::Light),
            Self::Dark => Some(TuiTheme::Dark),
        }
    }
}

/// `POST /v1/theme`: the theme of every page and terminal from now on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "ChooseThemeRequest", rename_all = "camelCase")]
pub struct ChooseThemeRequest {
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::IdempotencyKey"))]
    pub idempotency_key: String,
    pub theme: Theme,
}

impl Colours {
    /// The colours `text` names, as a row records them.
    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|colours| colours.as_str() == text)
    }
}

/// `POST /v1/theme/colours`: the colours of every page and terminal from now on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "ChooseColoursRequest", rename_all = "camelCase")]
pub struct ChooseColoursRequest {
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::IdempotencyKey"))]
    pub idempotency_key: String,
    pub colours: Colours,
}

/// `POST /v1/theme/look`: the look of the page the human is using, which terminals take under
/// `System`. Under a chosen light or dark it changes nothing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "PageLookRequest", rename_all = "camelCase")]
pub struct PageLookRequest {
    #[cfg_attr(feature = "schema", schemars(with = "crate::schema::IdempotencyKey"))]
    pub idempotency_key: String,
    pub look: TuiTheme,
}

/// The terminals that kept their old look, as what runs them didn't take the new one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(remote = "ThemeResponse", rename_all = "camelCase")]
pub struct ThemeResponse {
    pub kept: Vec<TerminalId>,
    /// Those of `kept` that run on a holder older than the colours, which they keep as long as
    /// they live: asking again changes nothing.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub older: Vec<TerminalId>,
}

crate::object::objects!(
    ChooseThemeRequest,
    ChooseColoursRequest,
    PageLookRequest,
    ThemeResponse
);
