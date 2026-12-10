//! Colour theme, as in pnex-rust: `data-theme` on `<html>` switches the CSS
//! variables of `style/dark.css`. The choice is kept in localStorage.

const KEY: &str = "pnex-flow.theme";

/// Applies the stored theme, or the OS preference when there is none.
pub fn restore() {
    let _ = dioxus::document::eval(&format!(
        "var p=localStorage.getItem('{KEY}');\
         if(!p){{p=window.matchMedia('(prefers-color-scheme: dark)').matches?'dark':'light';}}\
         document.documentElement.setAttribute('data-theme',p);"
    ));
}

/// Switches between light and dark and remembers the choice.
pub fn toggle() {
    let _ = dioxus::document::eval(&format!(
        "var e=document.documentElement;\
         var p=e.getAttribute('data-theme')==='dark'?'light':'dark';\
         e.setAttribute('data-theme',p);localStorage.setItem('{KEY}',p);"
    ));
}
