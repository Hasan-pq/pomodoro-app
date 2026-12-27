//! Uygulama geneli klavye kısayolları.
//!
//! Not: Linux'ta GPUI basılabilir karakterleri önce keybinding'lere yönlendirir.
//! Bu yüzden `main.rs` içindeki aksiyon işleyicileri metin girişi odaktayken
//! `cx.propagate()` çağırıp erken çıkar; olay TextInput'a ulaşır ve `Space`,
//! `R`, `S`, `T` gibi karakterler yazılabilir.

use gpui::{App, KeyBinding};

use crate::text_input;
use crate::{
    CloseSettings, FocusTaskInput, QuitApp, ResetTimer, SkipPhase, ToggleSettings, ToggleTimer,
};

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("space", ToggleTimer, None),
        KeyBinding::new("r", ResetTimer, None),
        KeyBinding::new("s", SkipPhase, None),
        KeyBinding::new("t", FocusTaskInput, None),
        KeyBinding::new("ctrl-,", ToggleSettings, None),
        KeyBinding::new("escape", CloseSettings, None),
        KeyBinding::new("ctrl-q", QuitApp, None),
    ]);

    // Metin girişi bileşeninin kendi tuşları (backspace, ok tuşları, enter, kopyala/yapıştır…).
    text_input::bind_keys(cx);
}
