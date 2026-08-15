#![allow(dead_code)]

use leptos::prelude::*;

use crate::theme;

/// Native `title` tooltip: browser-rendered, unthemed, and invisible on touch.
/// A placeholder until a positioned popover exists, so do not use it for
/// anything the user must see.
#[component]
pub fn Tooltip(#[prop(into)] label: String, children: Children) -> impl IntoView {
    let cls = theme::class("display: inline-flex;");
    view! { <span class=cls title=label>{children()}</span> }
}
