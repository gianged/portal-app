use leptos::prelude::*;

use crate::theme::{self, color, typography};

#[derive(Clone, Copy, Default)]
pub enum AvatarSize {
    Sm,
    #[default]
    Md,
    Lg,
}

impl AvatarSize {
    pub(crate) fn dimension(self) -> &'static str {
        match self {
            Self::Sm => "24px",
            Self::Md => "32px",
            Self::Lg => "40px",
        }
    }

    pub(crate) fn font_size(self) -> &'static str {
        match self {
            Self::Sm => typography::TEXT_COUNT,
            Self::Md => typography::TEXT_CAPTION,
            Self::Lg => typography::TEXT_BODY,
        }
    }
}

fn initials(name: &str) -> String {
    name.split_whitespace()
        .take(2)
        .filter_map(|w| w.chars().next())
        .collect::<String>()
        .to_uppercase()
}

/// Circular initials avatar. `name` supplies both the initials (first letter of
/// the first two words) and the hover title. `tone` indexes
/// [`color::AVATAR_TONES`] and wraps, so derive it from a stable per-user value
/// (see [`crate::util::format::tone_for`]) or the same person changes colour
/// between screens.
#[component]
pub fn Avatar(
    #[prop(into)] name: String,
    #[prop(optional)] tone: usize,
    #[prop(optional)] size: AvatarSize,
) -> impl IntoView {
    let (bg, fg) = color::AVATAR_TONES[tone % color::AVATAR_TONES.len()];
    let initials = initials(&name);
    let dim = size.dimension();
    let fs = size.font_size();
    let cls = theme::class(format!(
        "display: inline-flex; align-items: center; justify-content: center; \
         width: {dim}; height: {dim}; border-radius: 50%; \
         background: {bg}; color: {fg}; \
         font-family: {ff}; font-size: {fs}; font-weight: {fw}; \
         flex-shrink: 0; user-select: none;",
        ff = typography::FONT_SANS,
        fw = typography::WEIGHT_SEMIBOLD,
    ));
    view! { <span class=cls title=name>{initials}</span> }
}
