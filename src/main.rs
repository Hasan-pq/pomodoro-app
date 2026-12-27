mod models;
mod shortcuts;
mod stats;
mod storage;
mod tasks;
mod text_input;
mod theme;

use std::collections::HashMap;
use std::f32::consts::TAU;
use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use async_channel::Sender;
use gpui::{
    AnyElement, App, AsyncApp, Background, Bounds, BoxShadow, Context, Entity, FocusHandle,
    FontWeight, Global, Hsla, LineCap, LineJoin, Path, PathBuilder, PathStyle, Pixels, QuitMode,
    Render, Rgba, SharedString, StrokeOptions, Task, TitlebarOptions, Window, WindowBounds,
    WindowOptions, actions, canvas, div, linear_color_stop, linear_gradient, point, prelude::*, px,
    relative, size,
};
use gpui_platform::application;
use notify_rust::{Notification, Timeout};
use serde::{Deserialize, Serialize};
use zbus::fdo::{RequestNameFlags, RequestNameReply};
use zbus::{Connection, OwnedObjectPath, OwnedVariant, Str, Variant, interface};

use crate::models::{AppData, NotificationSound, ThemeMode};
use crate::text_input::{TextInput, TextInputEvent};
use crate::theme::{Palette, system_prefers_dark};

actions!(
    pomodoro,
    [
        ToggleTimer,
        ResetTimer,
        SkipPhase,
        FocusTaskInput,
        ToggleSettings,
        CloseSettings,
        QuitApp
    ]
);

const RING_SIZE: f32 = 272.0;
const RING_STROKE: f32 = 12.0;

const FOCUS_MIN: u32 = 1;
const FOCUS_MAX: u32 = 120;
const SHORT_BREAK_MIN: u32 = 1;
const SHORT_BREAK_MAX: u32 = 60;
const LONG_BREAK_MIN: u32 = 1;
const LONG_BREAK_MAX: u32 = 120;
const INTERVAL_MIN: u32 = 2;
const INTERVAL_MAX: u32 = 10;
const DAILY_GOAL_MIN: u32 = 1;
const DAILY_GOAL_MAX: u32 = 24;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Focus,
    ShortBreak,
    LongBreak,
}

impl Phase {
    const ALL: [Phase; 3] = [Phase::Focus, Phase::ShortBreak, Phase::LongBreak];

    fn label(self) -> &'static str {
        match self {
            Phase::Focus => "Odak",
            Phase::ShortBreak => "Kısa Mola",
            Phase::LongBreak => "Uzun Mola",
        }
    }

    fn accent_hsla(self, palette: &Palette) -> Hsla {
        palette.phase_accent(self).into()
    }

    fn idle_hint(self) -> &'static str {
        match self {
            Phase::Focus => "Bir seans başlatmak için Başlat'a bas.",
            Phase::ShortBreak => "Kısa bir nefes molası ver.",
            Phase::LongBreak => "Uzun molanın tadını çıkar.",
        }
    }

    fn running_hint(self) -> &'static str {
        match self {
            Phase::Focus => "Odaklan...",
            Phase::ShortBreak => "Mola sürüyor...",
            Phase::LongBreak => "Uzun mola sürüyor...",
        }
    }
}

/// Ana ekran sekmeleri.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum View {
    Timer,
    Tasks,
    Stats,
}

impl View {
    const ALL: [View; 3] = [View::Timer, View::Tasks, View::Stats];

    fn label(self) -> &'static str {
        match self {
            View::Timer => "Zamanlayıcı",
            View::Tasks => "Görevler",
            View::Stats => "İstatistik",
        }
    }

    fn subtitle(self) -> &'static str {
        match self {
            View::Timer => "Odaklan, çalış, dinlen.",
            View::Tasks => "Planla, takip et, tamamla.",
            View::Stats => "Odak geçmişin ve eğilimlerin.",
        }
    }

    fn icon(self) -> &'static str {
        match self {
            View::Timer => "◷",
            View::Tasks => "✓",
            View::Stats => "◔",
        }
    }

    fn id(self) -> &'static str {
        match self {
            View::Timer => "timer",
            View::Tasks => "tasks",
            View::Stats => "stats",
        }
    }
}

/// Görev listesi filtresi.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum TaskFilter {
    #[default]
    All,
    Active,
    Done,
}

impl TaskFilter {
    pub(crate) const ALL: [TaskFilter; 3] = [TaskFilter::All, TaskFilter::Active, TaskFilter::Done];

    pub(crate) fn label(self) -> &'static str {
        match self {
            TaskFilter::All => "Tümü",
            TaskFilter::Active => "Aktif",
            TaskFilter::Done => "Tamamlanan",
        }
    }

    pub(crate) fn id(self) -> &'static str {
        match self {
            TaskFilter::All => "all",
            TaskFilter::Active => "active",
            TaskFilter::Done => "done",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
struct Settings {
    focus_minutes: u32,
    short_break_minutes: u32,
    long_break_minutes: u32,
    long_break_interval: u32,
    auto_start_next: bool,
    notifications: bool,
    notification_sound: bool,
    sound_choice: NotificationSound,
    custom_sound_path: String,
    daily_goal: u32,
    theme: ThemeMode,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            focus_minutes: 25,
            short_break_minutes: 5,
            long_break_minutes: 15,
            long_break_interval: 4,
            auto_start_next: false,
            notifications: true,
            notification_sound: true,
            sound_choice: NotificationSound::Complete,
            custom_sound_path: String::new(),
            daily_goal: 8,
            theme: ThemeMode::default(),
        }
    }
}

impl Settings {
    fn load() -> Self {
        let Some(path) = config_path() else {
            return Self::default();
        };
        let Ok(contents) = fs::read_to_string(path) else {
            return Self::default();
        };
        let mut settings: Self = serde_json::from_str(&contents).unwrap_or_default();
        settings.clamp();
        settings
    }

    fn save(&self) {
        let Some(path) = config_path() else {
            return;
        };
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(json) = serde_json::to_string_pretty(self) {
            let _ = fs::write(path, json);
        }
    }

    fn clamp(&mut self) {
        self.focus_minutes = self.focus_minutes.clamp(FOCUS_MIN, FOCUS_MAX);
        self.short_break_minutes = self
            .short_break_minutes
            .clamp(SHORT_BREAK_MIN, SHORT_BREAK_MAX);
        self.long_break_minutes = self
            .long_break_minutes
            .clamp(LONG_BREAK_MIN, LONG_BREAK_MAX);
        self.long_break_interval = self.long_break_interval.clamp(INTERVAL_MIN, INTERVAL_MAX);
        self.daily_goal = self.daily_goal.clamp(DAILY_GOAL_MIN, DAILY_GOAL_MAX);
    }

    fn minutes(&self, phase: Phase) -> u32 {
        match phase {
            Phase::Focus => self.focus_minutes,
            Phase::ShortBreak => self.short_break_minutes,
            Phase::LongBreak => self.long_break_minutes,
        }
    }

    fn duration(&self, phase: Phase) -> Duration {
        Duration::from_secs(self.minutes(phase) as u64 * 60)
    }
}

fn config_path() -> Option<PathBuf> {
    dirs::config_dir().map(|dir| dir.join("pomodoro").join("config.json"))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SettingKind {
    Focus,
    ShortBreak,
    LongBreak,
    Interval,
    DailyGoal,
}

impl SettingKind {
    const ALL: [SettingKind; 5] = [
        SettingKind::Focus,
        SettingKind::ShortBreak,
        SettingKind::LongBreak,
        SettingKind::Interval,
        SettingKind::DailyGoal,
    ];

    fn id(self) -> &'static str {
        match self {
            SettingKind::Focus => "focus",
            SettingKind::ShortBreak => "short-break",
            SettingKind::LongBreak => "long-break",
            SettingKind::Interval => "interval",
            SettingKind::DailyGoal => "daily-goal",
        }
    }

    fn title(self) -> &'static str {
        match self {
            SettingKind::Focus => "Odak süresi",
            SettingKind::ShortBreak => "Kısa mola",
            SettingKind::LongBreak => "Uzun mola",
            SettingKind::Interval => "Uzun mola aralığı",
            SettingKind::DailyGoal => "Günlük hedef",
        }
    }

    fn hint(self) -> &'static str {
        match self {
            SettingKind::Focus => "Çalışma seansı",
            SettingKind::ShortBreak => "Odak arası dinlenme",
            SettingKind::LongBreak => "Döngü sonu dinlenme",
            SettingKind::Interval => "Kaç odakta bir uzun mola",
            SettingKind::DailyGoal => "Günde tamamlanacak odak seansı",
        }
    }

    fn unit(self) -> &'static str {
        match self {
            SettingKind::Interval | SettingKind::DailyGoal => "odak",
            _ => "dk",
        }
    }

    fn accent(self, palette: &Palette) -> Rgba {
        palette.setting_accent(self)
    }

    fn bounds(self) -> (u32, u32) {
        match self {
            SettingKind::Focus => (FOCUS_MIN, FOCUS_MAX),
            SettingKind::ShortBreak => (SHORT_BREAK_MIN, SHORT_BREAK_MAX),
            SettingKind::LongBreak => (LONG_BREAK_MIN, LONG_BREAK_MAX),
            SettingKind::Interval => (INTERVAL_MIN, INTERVAL_MAX),
            SettingKind::DailyGoal => (DAILY_GOAL_MIN, DAILY_GOAL_MAX),
        }
    }

    fn current(self, settings: &Settings) -> u32 {
        match self {
            SettingKind::Focus => settings.focus_minutes,
            SettingKind::ShortBreak => settings.short_break_minutes,
            SettingKind::LongBreak => settings.long_break_minutes,
            SettingKind::Interval => settings.long_break_interval,
            SettingKind::DailyGoal => settings.daily_goal,
        }
    }

    fn assign(self, settings: &mut Settings, value: u32) {
        match self {
            SettingKind::Focus => settings.focus_minutes = value,
            SettingKind::ShortBreak => settings.short_break_minutes = value,
            SettingKind::LongBreak => settings.long_break_minutes = value,
            SettingKind::Interval => settings.long_break_interval = value,
            SettingKind::DailyGoal => settings.daily_goal = value,
        }
    }

    fn phase(self) -> Option<Phase> {
        match self {
            SettingKind::Focus => Some(Phase::Focus),
            SettingKind::ShortBreak => Some(Phase::ShortBreak),
            SettingKind::LongBreak => Some(Phase::LongBreak),
            SettingKind::Interval | SettingKind::DailyGoal => None,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ToggleKind {
    AutoStart,
    Notifications,
    Sound,
}

impl ToggleKind {
    const ALL: [ToggleKind; 3] = [
        ToggleKind::AutoStart,
        ToggleKind::Notifications,
        ToggleKind::Sound,
    ];

    fn id(self) -> &'static str {
        match self {
            ToggleKind::AutoStart => "auto-start",
            ToggleKind::Notifications => "notifications",
            ToggleKind::Sound => "sound",
        }
    }

    fn title(self) -> &'static str {
        match self {
            ToggleKind::AutoStart => "Otomatik başlat",
            ToggleKind::Notifications => "Masaüstü bildirimleri",
            ToggleKind::Sound => "Bildirim sesi",
        }
    }

    fn hint(self) -> &'static str {
        match self {
            ToggleKind::AutoStart => "Aşama bitince sıradaki aşama kendiliğinden başlar",
            ToggleKind::Notifications => "Süre bittiğinde sistem bildirimi gönderilir",
            ToggleKind::Sound => "Destekleyen masaüstü ortamlarında ses çalar",
        }
    }

    fn current(self, settings: &Settings) -> bool {
        match self {
            ToggleKind::AutoStart => settings.auto_start_next,
            ToggleKind::Notifications => settings.notifications,
            ToggleKind::Sound => settings.notification_sound,
        }
    }

    fn enabled(self, settings: &Settings) -> bool {
        match self {
            ToggleKind::Sound => settings.notifications,
            _ => true,
        }
    }

    fn flip(self, settings: &mut Settings) {
        match self {
            ToggleKind::AutoStart => settings.auto_start_next = !settings.auto_start_next,
            ToggleKind::Notifications => settings.notifications = !settings.notifications,
            ToggleKind::Sound => settings.notification_sound = !settings.notification_sound,
        }
    }
}

#[derive(Clone, Copy, Debug)]
enum AppEvent {
    ShowWindow,
    ToggleTimer,
    ResetTimer,
    SkipPhase,
    Quit,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct TraySnapshot {
    running: bool,
    phase_label: String,
    time_label: String,
}

enum TrayCommand {
    Update(TraySnapshot),
}

struct AppState {
    pomodoro: Entity<Pomodoro>,
}

impl Global for AppState {}

struct Pomodoro {
    focus_handle: FocusHandle,
    phase: Phase,
    total: Duration,
    remaining_secs: u64,
    progress: f32,
    running: bool,
    deadline: Option<Instant>,
    completed_sessions: u32,
    cycle_focus: u32,
    status: Option<SharedString>,
    settings: Settings,
    show_settings: bool,
    palette: Palette,
    system_dark: bool,
    view: View,
    data: AppData,
    task_input: Entity<TextInput>,
    edit_input: Entity<TextInput>,
    sound_input: Entity<TextInput>,
    task_filter: TaskFilter,
    task_estimate: u32,
    edit_estimate: u32,
    editing_task: Option<u64>,
    refocus_pending: bool,
    events_tx: Sender<AppEvent>,
    tray_tx: Option<Sender<TrayCommand>>,
    _ticker: Task<()>,
}

impl Pomodoro {
    fn new(
        cx: &mut Context<Self>,
        settings: Settings,
        events_tx: Sender<AppEvent>,
        tray_tx: Option<Sender<TrayCommand>>,
    ) -> Self {
        let focus_handle = cx.focus_handle();
        let phase = Phase::Focus;
        let total = settings.duration(phase);
        let system_dark = system_prefers_dark();
        let palette = Palette::for_mode(settings.theme, system_dark);
        let data = storage::load_data();

        let task_input = TextInput::new("Yeni görev ekle...", palette, cx);
        let edit_input = TextInput::new("Görev başlığı", palette, cx);
        let sound_input = TextInput::new(
            "Ses dosyası yolu (ör. /home/kullanici/ses.ogg)",
            palette,
            cx,
        );
        let custom_sound_path = settings.custom_sound_path.clone();
        sound_input.update(cx, |input, cx| input.set_text_silent(custom_sound_path, cx));

        // "Ekle" formundan Enter ile gelen başlığı göreve çevir.
        cx.subscribe(&task_input, |this, _input, event: &TextInputEvent, cx| {
            let TextInputEvent::Submit(title) = event;
            this.add_task(title.clone());
            cx.notify();
        })
        .detach();

        // Düzenleme formundan Enter ile gelen başlığı kaydet.
        cx.subscribe(&edit_input, |this, _input, event: &TextInputEvent, cx| {
            let TextInputEvent::Submit(title) = event;
            this.save_edit(title.clone());
            cx.notify();
        })
        .detach();

        // Özel ses dosyası yolu Enter ile kaydedilir.
        cx.subscribe(&sound_input, |this, _input, event: &TextInputEvent, cx| {
            let TextInputEvent::Submit(path) = event;
            this.set_custom_sound_path(path.clone(), cx);
            cx.notify();
        })
        .detach();

        Self {
            focus_handle,
            phase,
            total,
            remaining_secs: total.as_secs(),
            progress: 1.0,
            running: false,
            deadline: None,
            completed_sessions: 0,
            cycle_focus: 0,
            status: None,
            settings,
            show_settings: false,
            palette,
            system_dark,
            view: View::Timer,
            data,
            task_input,
            edit_input,
            sound_input,
            task_filter: TaskFilter::All,
            task_estimate: 1,
            edit_estimate: 1,
            editing_task: None,
            refocus_pending: false,
            events_tx,
            tray_tx,
            _ticker: Task::ready(()),
        }
    }

    /// Metin girişi alanlarından biri şu anda odaklı mı?
    /// Kısayollar (Space/R/S/T) girişteyken tetiklenmesin diye kontrol edilir.
    fn text_input_focused(&self, window: &Window, cx: &App) -> bool {
        let task_handle = self.task_input.read(cx).handle(cx);
        let edit_handle = self.edit_input.read(cx).handle(cx);
        let sound_handle = self.sound_input.read(cx).handle(cx);
        task_handle.is_focused(window)
            || edit_handle.is_focused(window)
            || sound_handle.is_focused(window)
    }

    fn set_sound_choice(&mut self, choice: NotificationSound, cx: &mut Context<Self>) {
        if self.settings.sound_choice == choice {
            return;
        }
        self.settings.sound_choice = choice;
        self.settings.save();
        cx.notify();
    }

    fn set_custom_sound_path(&mut self, path: String, cx: &mut Context<Self>) {
        let path = path.trim().to_string();
        if self.settings.custom_sound_path == path {
            return;
        }
        self.settings.custom_sound_path = path;
        self.settings.save();
        cx.notify();
    }

    fn preview_sound(&mut self, cx: &mut Context<Self>) {
        if self.settings.sound_choice == NotificationSound::Custom {
            let path = self.sound_input.read(cx).content().trim().to_string();
            if self.settings.custom_sound_path != path {
                self.settings.custom_sound_path = path;
                self.settings.save();
            }
        }
        self.test_notification(cx);
    }

    fn switch_view(&mut self, view: View, window: &mut Window, cx: &mut Context<Self>) {
        if self.view == view && !self.show_settings {
            return;
        }
        self.show_settings = false;
        self.view = view;
        if self.editing_task.take().is_some() {
            self.edit_input
                .update(cx, |input, cx| input.reset(window, cx));
        }
        window.focus(&self.focus_handle, cx);
        cx.notify();
    }

    /// `settings.theme` ve sistem tercihinden paleti yeniden hesaplar.
    pub(crate) fn apply_theme(&mut self, cx: &mut Context<Self>) {
        self.palette = Palette::for_mode(self.settings.theme, self.system_dark);
        let palette = self.palette;
        self.task_input
            .update(cx, |input, cx| input.set_palette(palette, cx));
        self.edit_input
            .update(cx, |input, cx| input.set_palette(palette, cx));
        self.sound_input
            .update(cx, |input, cx| input.set_palette(palette, cx));
    }

    fn set_theme(&mut self, mode: ThemeMode, cx: &mut Context<Self>) {
        if self.settings.theme == mode {
            return;
        }
        self.settings.theme = mode;
        if mode == ThemeMode::System {
            self.system_dark = system_prefers_dark();
        }
        self.apply_theme(cx);
        self.settings.save();
        cx.notify();
    }

    fn tray_snapshot(&self) -> TraySnapshot {
        TraySnapshot {
            running: self.running,
            phase_label: self.phase.label().to_owned(),
            time_label: self.time_label(),
        }
    }

    fn push_tray_state(&self) {
        if let Some(tray_tx) = &self.tray_tx {
            let _ = tray_tx.try_send(TrayCommand::Update(self.tray_snapshot()));
        }
    }

    fn start_ticker(cx: &mut Context<Self>) -> Task<()> {
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(50))
                    .await;

                let keep_running = this.update(cx, |this, cx| {
                    this.on_tick(cx);
                    this.running
                });
                match keep_running {
                    Ok(true) => {}
                    _ => break,
                }
            }
        })
    }

    fn on_tick(&mut self, cx: &mut Context<Self>) {
        if !self.running {
            return;
        }
        let Some(deadline) = self.deadline else {
            return;
        };

        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            self.remaining_secs = 0;
            self.progress = 0.0;
            self.complete_phase(cx);
            return;
        }

        let secs = remaining.as_secs() + u64::from(remaining.subsec_nanos() > 0);
        let progress = (remaining.as_secs_f32() / self.total.as_secs_f32()).clamp(0.0, 1.0);

        if secs != self.remaining_secs || (progress - self.progress).abs() > 0.0005 {
            self.remaining_secs = secs;
            self.progress = progress;
            self.push_tray_state();
            cx.notify();
        }
    }

    fn complete_phase(&mut self, cx: &mut Context<Self>) {
        let finished = self.phase;
        let interval = self.settings.long_break_interval;

        let (message, notif_title, notif_body): (String, &'static str, String) = match finished {
            Phase::Focus => {
                self.record_focus_session(self.total.as_secs());
                self.completed_sessions += 1;
                self.cycle_focus = self.cycle_focus.saturating_add(1);
                if self.cycle_focus >= interval {
                    self.phase = Phase::LongBreak;
                    (
                        format!("{interval} odak tamamlandı! Uzun mola zamanı."),
                        "Odak tamamlandı!",
                        format!(
                            "Uzun mola zamanı. {} dakika dinlen.",
                            self.settings.long_break_minutes
                        ),
                    )
                } else {
                    self.phase = Phase::ShortBreak;
                    (
                        "Odak tamamlandı! Kısa mola zamanı.".to_string(),
                        "Odak tamamlandı!",
                        format!(
                            "Kısa mola zamanı. {} dakika dinlen.",
                            self.settings.short_break_minutes
                        ),
                    )
                }
            }
            Phase::ShortBreak => {
                self.phase = Phase::Focus;
                (
                    "Mola bitti! Yeni bir odak seansı başlat.".to_string(),
                    "Kısa mola bitti!",
                    format!(
                        "Yeni bir odak seansına hazırsın ({} dk).",
                        self.settings.focus_minutes
                    ),
                )
            }
            Phase::LongBreak => {
                self.cycle_focus = 0;
                self.phase = Phase::Focus;
                (
                    "Uzun mola bitti! Yeni döngüye hazırsın.".to_string(),
                    "Uzun mola bitti!",
                    format!(
                        "Yeni döngüye hazırsın. Odak süresi: {} dk.",
                        self.settings.focus_minutes
                    ),
                )
            }
        };

        self.total = self.settings.duration(self.phase);
        self.remaining_secs = self.total.as_secs();
        self.progress = 1.0;

        if self.settings.notifications {
            let (sound_name, custom_sound) = sound_for_settings(&self.settings);
            send_notification(
                notif_title,
                &notif_body,
                sound_name,
                custom_sound,
                self.events_tx.clone(),
            );
        }

        if self.settings.auto_start_next {
            // Ticker döngüsü hâlâ çalışıyor; running=true kaldığı için yeni aşamayı
            // takip etmeye devam eder.
            self.running = true;
            self.deadline = Some(Instant::now() + self.total);
            self.status = Some(format!("{message} Otomatik başladı.").into());
        } else {
            self.running = false;
            self.deadline = None;
            self.status = Some(message.into());
        }

        self.push_tray_state();
        cx.notify();
    }

    fn toggle(&mut self, cx: &mut Context<Self>) {
        if self.running {
            let remaining = self
                .deadline
                .map(|deadline| deadline.saturating_duration_since(Instant::now()))
                .unwrap_or_default();
            self.running = false;
            self.deadline = None;
            self.remaining_secs = remaining.as_secs() + u64::from(remaining.subsec_nanos() > 0);
            self.progress = (remaining.as_secs_f32() / self.total.as_secs_f32()).clamp(0.0, 1.0);
            self.status = Some("Duraklatıldı.".into());
            self._ticker = Task::ready(());
        } else {
            if self.remaining_secs == 0 {
                self.remaining_secs = self.total.as_secs();
                self.progress = 1.0;
            }
            self.running = true;
            self.status = None;
            self.deadline = Some(
                Instant::now() + Duration::from_secs_f32(self.progress * self.total.as_secs_f32()),
            );
            self._ticker = Self::start_ticker(cx);
        }
        self.push_tray_state();
        cx.notify();
    }

    fn reset(&mut self, cx: &mut Context<Self>) {
        self.running = false;
        self.deadline = None;
        self.total = self.settings.duration(self.phase);
        self.remaining_secs = self.total.as_secs();
        self.progress = 1.0;
        self.status = Some("Zamanlayıcı sıfırlandı.".into());
        self._ticker = Task::ready(());
        self.push_tray_state();
        cx.notify();
    }

    fn select_phase(&mut self, phase: Phase, cx: &mut Context<Self>) {
        self.phase = phase;
        self.total = self.settings.duration(phase);
        self.remaining_secs = self.total.as_secs();
        self.progress = 1.0;
        self.running = false;
        self.deadline = None;
        self.status = None;
        self._ticker = Task::ready(());
        self.push_tray_state();
        cx.notify();
    }

    fn skip_phase(&mut self, cx: &mut Context<Self>) {
        // Odak aşamasından atlanınca tamamlanan seans sayılmaz, kısa molaya geçilir.
        self.phase = match self.phase {
            Phase::Focus => Phase::ShortBreak,
            Phase::ShortBreak => Phase::Focus,
            Phase::LongBreak => {
                self.cycle_focus = 0;
                Phase::Focus
            }
        };
        self.total = self.settings.duration(self.phase);
        self.remaining_secs = self.total.as_secs();
        self.progress = 1.0;
        self.running = false;
        self.deadline = None;
        self.status = Some("Aşama atlandı.".into());
        self._ticker = Task::ready(());
        self.push_tray_state();
        cx.notify();
    }

    fn adjust_setting(&mut self, kind: SettingKind, delta: i32, cx: &mut Context<Self>) {
        let (min, max) = kind.bounds();
        let current = kind.current(&self.settings);
        let next = (current as i32 + delta).clamp(min as i32, max as i32) as u32;
        if next == current {
            return;
        }

        kind.assign(&mut self.settings, next);

        if kind == SettingKind::Interval {
            self.cycle_focus = self.cycle_focus.min(self.settings.long_break_interval);
        }

        if let Some(phase) = kind.phase() {
            if phase == self.phase && !self.running {
                self.total = self.settings.duration(self.phase);
                self.remaining_secs = self.total.as_secs();
                self.progress = 1.0;
                self.status = None;
            }
        }

        self.settings.save();
        self.push_tray_state();
        cx.notify();
    }

    fn toggle_bool(&mut self, kind: ToggleKind, cx: &mut Context<Self>) {
        if !kind.enabled(&self.settings) {
            return;
        }
        kind.flip(&mut self.settings);
        self.settings.save();
        cx.notify();
    }

    fn reset_settings(&mut self, cx: &mut Context<Self>) {
        self.settings = Settings::default();
        self.system_dark = system_prefers_dark();
        self.apply_theme(cx);
        let path = self.settings.custom_sound_path.clone();
        self.sound_input
            .update(cx, |input, cx| input.set_text_silent(path, cx));
        self.cycle_focus = self.cycle_focus.min(self.settings.long_break_interval);
        if !self.running {
            self.total = self.settings.duration(self.phase);
            self.remaining_secs = self.total.as_secs();
            self.progress = 1.0;
            self.status = None;
        }
        self.settings.save();
        self.push_tray_state();
        cx.notify();
    }

    fn test_notification(&mut self, _cx: &mut Context<Self>) {
        if !self.settings.notifications {
            return;
        }
        let (sound_name, custom_sound) = sound_for_settings(&self.settings);
        send_notification(
            "Pomodoro bildirimi",
            "Bildirimler çalışıyor. Süre bitince burada olacağım!",
            sound_name,
            custom_sound,
            self.events_tx.clone(),
        );
    }

    fn toggle_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show_settings = !self.show_settings;
        if self.show_settings && self.editing_task.take().is_some() {
            self.edit_input
                .update(cx, |input, cx| input.reset(window, cx));
        }
        if self.show_settings {
            let path = self.settings.custom_sound_path.clone();
            self.sound_input
                .update(cx, |input, cx| input.set_content(path, window, cx));
        }
        window.focus(&self.focus_handle, cx);
        cx.notify();
    }

    fn close_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Escape: önce açık görev düzenlemesini iptal et, yoksa ayarları kapat.
        if self.editing_task.is_some() {
            self.cancel_edit(window, cx);
            return;
        }
        if self.show_settings {
            self.show_settings = false;
            window.focus(&self.focus_handle, cx);
            cx.notify();
        }
    }

    fn on_toggle_action(&mut self, _: &ToggleTimer, window: &mut Window, cx: &mut Context<Self>) {
        // Metin girişi odaktayken kısayolu tüketme; olayı TextInput'a geçir ki
        // boşluk karakteri yazılabilsin.
        if self.text_input_focused(window, cx) {
            cx.propagate();
            return;
        }
        if self.show_settings {
            return;
        }
        self.toggle(cx);
    }

    fn on_reset_action(&mut self, _: &ResetTimer, window: &mut Window, cx: &mut Context<Self>) {
        if self.text_input_focused(window, cx) {
            cx.propagate();
            return;
        }
        if self.show_settings {
            return;
        }
        self.reset(cx);
    }

    fn on_skip_action(&mut self, _: &SkipPhase, window: &mut Window, cx: &mut Context<Self>) {
        if self.text_input_focused(window, cx) {
            cx.propagate();
            return;
        }
        if self.show_settings {
            return;
        }
        self.skip_phase(cx);
    }

    fn on_focus_task_input_action(
        &mut self,
        _: &FocusTaskInput,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.text_input_focused(window, cx) {
            cx.propagate();
            return;
        }
        self.show_settings = false;
        if self.editing_task.take().is_some() {
            self.edit_input
                .update(cx, |input, cx| input.reset(window, cx));
        }
        self.view = View::Tasks;
        let handle = self.task_input.read(cx).handle(cx);
        window.focus(&handle, cx);
        cx.notify();
    }

    fn on_toggle_settings_action(
        &mut self,
        _: &ToggleSettings,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.toggle_settings(window, cx);
    }

    fn on_close_settings_action(
        &mut self,
        _: &CloseSettings,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_settings(window, cx);
    }

    fn on_quit_action(&mut self, _: &QuitApp, _: &mut Window, cx: &mut Context<Self>) {
        cx.quit();
    }

    fn time_label(&self) -> String {
        let secs = self.remaining_secs;
        format!("{:02}:{:02}", secs / 60, secs % 60)
    }

    fn status_line(&self) -> SharedString {
        if let Some(status) = &self.status {
            status.clone()
        } else if self.running {
            self.phase.running_hint().into()
        } else {
            self.phase.idle_hint().into()
        }
    }

    fn render_ring(&self) -> AnyElement {
        let progress = self.progress;
        let palette = self.palette;
        let accent_color = palette.phase_accent(self.phase);
        let track_color = palette.track;

        canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                let w = bounds.size.width.as_f32();
                let h = bounds.size.height.as_f32();
                let cx0 = bounds.origin.x.as_f32() + w / 2.0;
                let cy0 = bounds.origin.y.as_f32() + h / 2.0;
                let radius = (w.min(h) / 2.0 - RING_STROKE / 2.0 - 2.0).max(1.0);
                let center = point(px(cx0), px(cy0));

                // İnce dış halka: kadran hissi veren soluk kılavuz çizgi.
                if let Some(guide) = arc_path(center, radius + RING_STROKE + 2.0, 0.0, TAU) {
                    window.paint_path(guide, Background::from(track_color.opacity(0.4)));
                }

                // Arka plan halkası (tam daire)
                if let Some(track) = arc_path(center, radius, 0.0, TAU) {
                    window.paint_path(track, Background::from(track_color));
                }

                // Kalan süre yayı (üstten başlayıp saat yönünde)
                if progress > 0.001 {
                    let start = -std::f32::consts::FRAC_PI_2;
                    let end = start + TAU * progress.clamp(0.0, 1.0);
                    if let Some(arc) = arc_path(center, radius, start, end) {
                        window.paint_path(arc, Background::from(accent_color));
                    }
                }

                // Yayın ucundaki nokta + yumuşak ışıma
                if progress > 0.001 && progress < 0.999 {
                    let angle = -std::f32::consts::FRAC_PI_2 + TAU * progress;
                    let dot = point(
                        px(cx0 + radius * angle.cos()),
                        px(cy0 + radius * angle.sin()),
                    );
                    let glow_bounds = Bounds {
                        origin: point(px(dot.x.as_f32() - 10.0), px(dot.y.as_f32() - 10.0)),
                        size: size(px(20.0), px(20.0)),
                    };
                    window.paint_quad(gpui::quad(
                        glow_bounds,
                        px(10.0),
                        accent_color.opacity(0.25),
                        px(0.0),
                        gpui::transparent_black(),
                        gpui::BorderStyle::Solid,
                    ));
                    let dot_bounds = Bounds {
                        origin: point(px(dot.x.as_f32() - 5.0), px(dot.y.as_f32() - 5.0)),
                        size: size(px(10.0), px(10.0)),
                    };
                    window.paint_quad(gpui::quad(
                        dot_bounds,
                        px(5.0),
                        accent_color,
                        px(0.0),
                        gpui::transparent_black(),
                        gpui::BorderStyle::Solid,
                    ));
                }
            },
        )
        .size(px(RING_SIZE))
        .into_any_element()
    }

    fn render_sidebar(&self, cx: &mut Context<Self>) -> AnyElement {
        let palette = self.palette;
        let settings_open = self.show_settings;
        let stats = crate::stats::compute_stats(&self.data);
        let daily_goal = self.settings.daily_goal.max(1);
        let goal_ratio = (stats.today_pomodoros as f32 / daily_goal as f32).clamp(0.0, 1.0);
        let goal_reached = stats.today_pomodoros >= daily_goal as usize;
        let active_tasks = self.data.tasks.iter().filter(|task| !task.done).count();

        let nav_items = View::ALL.into_iter().map(|view| {
            let selected = self.view == view && !settings_open;
            let trailing = match view {
                View::Tasks if active_tasks > 0 => Some(active_tasks.to_string()),
                _ => None,
            };
            div()
                .id(SharedString::from(format!("nav-{}", view.id())))
                .w_full()
                .flex()
                .items_center()
                .gap_2()
                .px(px(12.0))
                .py(px(10.0))
                .rounded(px(14.0))
                .cursor_pointer()
                .text_sm()
                .font_weight(if selected {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::MEDIUM
                })
                .when(selected, |el| {
                    el.bg(palette.focus_accent.opacity(0.14))
                        .text_color(palette.focus_accent)
                })
                .when(!selected, |el| {
                    el.text_color(palette.muted)
                        .hover(move |style| style.bg(palette.hover_bg).text_color(palette.text))
                })
                .on_click(
                    cx.listener(move |this, _, window, cx| this.switch_view(view, window, cx)),
                )
                .child(
                    div()
                        .w(px(18.0))
                        .flex()
                        .justify_center()
                        .text_base()
                        .child(view.icon()),
                )
                .child(view.label())
                .when_some(trailing, |el, count| {
                    el.child(div().flex_1()).child(
                        div()
                            .px(px(7.0))
                            .py(px(1.0))
                            .rounded_full()
                            .bg(if selected {
                                palette.focus_accent.opacity(0.2)
                            } else {
                                palette.control_bg
                            })
                            .text_size(px(10.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(count),
                    )
                })
        });

        let brand = div()
            .flex()
            .items_center()
            .gap(px(10.0))
            .px(px(4.0))
            .pt(px(2.0))
            .child(
                div()
                    .size(px(40.0))
                    .rounded(px(13.0))
                    .bg(linear_gradient(
                        135.0,
                        linear_color_stop(palette.focus_accent, 0.0),
                        linear_color_stop(palette.focus_gradient_end, 1.0),
                    ))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_lg()
                    .font_weight(FontWeight::BOLD)
                    .text_color(palette.on_accent())
                    .shadow(vec![
                        BoxShadow::new(px(0.0), px(6.0), palette.focus_accent.opacity(0.35).into())
                            .blur_radius(px(16.0)),
                    ])
                    .child("P"),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .text_base()
                                    .font_weight(FontWeight::BOLD)
                                    .child("Pomodoro"),
                            )
                            .child(
                                div()
                                    .px(px(6.0))
                                    .py(px(1.0))
                                    .rounded_full()
                                    .bg(palette.focus_accent.opacity(0.14))
                                    .text_color(palette.focus_accent)
                                    .text_size(px(10.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child("v2"),
                            ),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(palette.muted)
                            .child("Odak stüdyosu"),
                    ),
            );

        let today_card = div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .p(px(14.0))
            .rounded(px(18.0))
            .bg(palette.subtle_bg)
            .border_1()
            .border_color(palette.subtle_border)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(10.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(palette.muted)
                            .child("BUGÜN"),
                    )
                    .child(div().size(px(7.0)).rounded_full().bg(if goal_reached {
                        palette.short_accent
                    } else {
                        palette.focus_accent
                    })),
            )
            .child(
                div()
                    .text_xl()
                    .font_weight(FontWeight::BOLD)
                    .child(crate::stats::format_duration(stats.today_secs)),
            )
            .child(
                div()
                    .w_full()
                    .h(px(6.0))
                    .rounded_full()
                    .bg(palette.track)
                    .child(
                        div()
                            .h(px(6.0))
                            .rounded_full()
                            .bg(if goal_reached {
                                palette.short_accent
                            } else {
                                palette.focus_accent
                            })
                            .w(relative(goal_ratio)),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_xs()
                            .text_color(palette.muted)
                            .child("Günlük hedef"),
                    )
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(if goal_reached {
                                palette.short_accent
                            } else {
                                palette.text
                            })
                            .child(format!("{}/{}", stats.today_pomodoros, daily_goal)),
                    ),
            );

        let settings_button = div()
            .id("settings-btn")
            .w_full()
            .flex()
            .items_center()
            .gap(px(10.0))
            .px(px(12.0))
            .py(px(10.0))
            .rounded(px(14.0))
            .cursor_pointer()
            .text_sm()
            .font_weight(FontWeight::MEDIUM)
            .when(settings_open, |el| {
                el.bg(palette.focus_accent).text_color(palette.on_accent())
            })
            .when(!settings_open, |el| {
                el.bg(palette.control_bg)
                    .border_1()
                    .border_color(palette.chip_border)
                    .text_color(palette.muted)
                    .hover(move |style| style.bg(palette.control_hover).text_color(palette.text))
            })
            .active(|style| style.opacity(0.8))
            .on_click(cx.listener(|this, _, window, cx| this.toggle_settings(window, cx)))
            .child(div().w(px(18.0)).flex().justify_center().child("⚙"))
            .child("Ayarlar")
            .child(
                div()
                    .flex_1()
                    .flex()
                    .justify_end()
                    .text_size(px(10.0))
                    .child("Ctrl+,"),
            );

        div()
            .w(px(224.0))
            .h_full()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .gap(px(18.0))
            .p(px(16.0))
            .rounded(px(24.0))
            .bg(palette.sidebar)
            .border_1()
            .border_color(palette.panel_border)
            .shadow(vec![
                BoxShadow::new(px(0.0), px(14.0), palette.shadow).blur_radius(px(32.0)),
            ])
            .child(brand)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .child(
                        div()
                            .px(px(12.0))
                            .pb(px(4.0))
                            .text_size(px(10.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(palette.hint)
                            .child("ÇALIŞMA ALANI"),
                    )
                    .children(nav_items),
            )
            .child(div().flex_1())
            .child(today_card)
            .child(settings_button)
            .into_any_element()
    }

    fn render_topbar(&self) -> AnyElement {
        let palette = self.palette;
        let (title, subtitle) = if self.show_settings {
            ("Ayarlar", "Deneyimini kişiselleştir.")
        } else {
            (self.view.label(), self.view.subtitle())
        };
        let accent = self.phase.accent_hsla(&palette);

        div()
            .w_full()
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(16.0))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .child(div().text_2xl().font_weight(FontWeight::BOLD).child(title))
                    .child(div().text_sm().text_color(palette.muted).child(subtitle)),
            )
            .child(
                div().flex().items_center().gap(px(8.0)).child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .px(px(12.0))
                        .py(px(7.0))
                        .rounded_full()
                        .bg(palette.panel)
                        .border_1()
                        .border_color(palette.panel_border)
                        .shadow(vec![
                            BoxShadow::new(px(0.0), px(4.0), palette.shadow).blur_radius(px(12.0)),
                        ])
                        .child(div().size(px(7.0)).rounded_full().bg(accent))
                        .child(
                            div()
                                .text_xs()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(palette.text)
                                .child(format!(
                                    "{} · {} seans",
                                    self.phase.label(),
                                    self.completed_sessions
                                )),
                        ),
                ),
            )
            .into_any_element()
    }

    fn render_timer(&self, cx: &mut Context<Self>) -> AnyElement {
        let palette = self.palette;
        let accent_rgba = palette.phase_accent(self.phase);
        let accent: Hsla = accent_rgba.into();
        let accent_soft = accent_rgba.opacity(0.08);
        let accent_faint = accent_rgba.opacity(0.14);

        // --- Aşama sekmeleri ---
        let tabs = Phase::ALL.into_iter().map(|phase| {
            let selected = phase == self.phase;
            let tab_accent = palette.phase_accent(phase);
            div()
                .id(SharedString::from(format!("tab-{}", phase.label())))
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .gap(px(6.0))
                .py(px(9.0))
                .rounded(px(12.0))
                .cursor_pointer()
                .text_sm()
                .font_weight(if selected {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::MEDIUM
                })
                .when(selected, |el| {
                    el.bg(tab_accent)
                        .text_color(palette.on_accent())
                        .shadow(vec![
                            BoxShadow::new(px(0.0), px(3.0), tab_accent.opacity(0.25).into())
                                .blur_radius(px(10.0)),
                        ])
                })
                .when(!selected, |el| {
                    el.text_color(palette.muted).hover(move |style| {
                        style.bg(tab_accent.opacity(0.12)).text_color(tab_accent)
                    })
                })
                .on_click(cx.listener(move |this, _, _, cx| this.select_phase(phase, cx)))
                .child(div().size(px(6.0)).rounded_full().bg(if selected {
                    palette.on_accent()
                } else {
                    tab_accent.opacity(0.7)
                }))
                .child(phase.label())
        });

        let tabs_container = div()
            .w_full()
            .flex()
            .gap(px(4.0))
            .p(px(4.0))
            .rounded(px(16.0))
            .bg(palette.tab_bar_bg)
            .border_1()
            .border_color(palette.subtle_border)
            .children(tabs);

        // --- Halka + süre + durum ---
        let ring_block = div()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(10.0))
            .child(
                div()
                    .relative()
                    .size(px(RING_SIZE))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        div()
                            .absolute()
                            .top(px(16.0))
                            .left(px(16.0))
                            .size(px(RING_SIZE - 32.0))
                            .rounded_full()
                            .bg(accent_soft),
                    )
                    .child(div().absolute().top_0().left_0().child(self.render_ring()))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .items_center()
                            .gap(px(2.0))
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(accent)
                                    .child(self.phase.label()),
                            )
                            .child(
                                div()
                                    .text_size(px(58.0))
                                    .font_weight(FontWeight::BOLD)
                                    .line_height(px(62.0))
                                    .child(self.time_label()),
                            )
                            .child(div().text_size(px(11.0)).text_color(palette.muted).child(
                                if self.running {
                                    "devam ediyor"
                                } else {
                                    "hazır"
                                },
                            )),
                    ),
            )
            .child(
                div()
                    .px(px(14.0))
                    .py(px(6.0))
                    .rounded_full()
                    .bg(accent_faint)
                    .text_xs()
                    .text_color(accent)
                    .child(self.status_line()),
            );

        // --- Kontroller ---
        let primary_button = div()
            .id("toggle-btn")
            .flex_1()
            .h(px(46.0))
            .flex()
            .items_center()
            .justify_center()
            .gap(px(8.0))
            .rounded(px(14.0))
            .bg(accent)
            .text_color(palette.on_accent())
            .font_weight(FontWeight::BOLD)
            .text_sm()
            .cursor_pointer()
            .shadow(vec![
                BoxShadow::new(px(0.0), px(6.0), accent.opacity(0.3)).blur_radius(px(16.0)),
            ])
            .hover(|style| style.opacity(0.92))
            .active(|style| style.opacity(0.78))
            .on_click(cx.listener(|this, _, _, cx| this.toggle(cx)))
            .child(if self.running { "❚❚" } else { "▶" })
            .child(if self.running { "Duraklat" } else { "Başlat" });

        let reset_button = div()
            .id("reset-btn")
            .h(px(46.0))
            .flex()
            .items_center()
            .justify_center()
            .px(px(15.0))
            .rounded(px(14.0))
            .bg(palette.control_bg)
            .border_1()
            .border_color(palette.chip_border)
            .text_color(palette.text)
            .text_sm()
            .font_weight(FontWeight::MEDIUM)
            .cursor_pointer()
            .hover(move |style| style.bg(palette.control_hover))
            .active(|style| style.opacity(0.75))
            .on_click(cx.listener(|this, _, _, cx| this.reset(cx)))
            .child("Sıfırla");

        let skip_button = div()
            .id("skip-btn")
            .h(px(46.0))
            .flex()
            .items_center()
            .justify_center()
            .px(px(15.0))
            .rounded(px(14.0))
            .bg(palette.control_bg)
            .border_1()
            .border_color(palette.chip_border)
            .text_color(palette.text)
            .text_sm()
            .font_weight(FontWeight::MEDIUM)
            .cursor_pointer()
            .hover(move |style| style.bg(palette.control_hover))
            .active(|style| style.opacity(0.75))
            .on_click(cx.listener(|this, _, _, cx| this.skip_phase(cx)))
            .child("Atla");

        let left_column = div()
            .flex_1()
            .min_w(px(0.0))
            .h_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_between()
            .gap(px(12.0))
            .child(tabs_container)
            .child(ring_block)
            .child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(primary_button)
                    .child(reset_button)
                    .child(skip_button),
            );

        // --- Sağ panel: aktif görev ---
        let active_task_body: AnyElement = match self.data.active_task().cloned() {
            Some(task) => {
                let ratio = task.progress_ratio();
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .truncate()
                            .child(task.title.clone()),
                    )
                    .child(
                        div()
                            .w_full()
                            .h(px(5.0))
                            .rounded_full()
                            .bg(palette.track)
                            .child(
                                div()
                                    .h(px(5.0))
                                    .rounded_full()
                                    .bg(palette.focus_accent)
                                    .w(relative(ratio)),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(div().text_xs().text_color(palette.muted).child("Pomodoro"))
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(palette.focus_accent)
                                    .child(format!("{}/{}", task.completed, task.estimated)),
                            ),
                    )
                    .into_any_element()
            }
            None => div()
                .w_full()
                .flex()
                .flex_col()
                .gap(px(4.0))
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::MEDIUM)
                        .child("Henüz görev seçilmedi"),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(palette.muted)
                        .child("Görevler sekmesinden bir görev seçebilirsin."),
                )
                .into_any_element(),
        };

        let active_task_card = div()
            .w_full()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .p(px(14.0))
            .rounded(px(18.0))
            .bg(palette.subtle_bg)
            .border_1()
            .border_color(palette.subtle_border)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(10.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(palette.muted)
                            .child("AKTİF GÖREV"),
                    )
                    .child(div().size(px(7.0)).rounded_full().bg(
                        if self.data.active_task().is_some() {
                            palette.focus_accent
                        } else {
                            palette.track
                        },
                    )),
            )
            .child(active_task_body);

        // --- Sağ panel: döngü ---
        let interval = self.settings.long_break_interval;
        let mut dots = Vec::new();
        for i in 0..interval {
            let done = i < self.cycle_focus;
            dots.push(div().w(px(16.0)).h(px(6.0)).rounded_full().bg(if done {
                accent_rgba
            } else {
                palette.dot_off
            }));
        }

        let remaining_to_long = interval.saturating_sub(self.cycle_focus);
        let cycle_hint = if self.phase == Phase::LongBreak {
            "Uzun mola zamanı!".to_string()
        } else if remaining_to_long == 0 {
            "Sonraki odak sonrası uzun mola".to_string()
        } else if remaining_to_long == 1 {
            "Uzun molaya 1 odak kaldı".to_string()
        } else {
            format!("Uzun molaya {} odak kaldı", remaining_to_long)
        };

        let cycle_card = div()
            .w_full()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .p(px(14.0))
            .rounded(px(18.0))
            .bg(palette.subtle_bg)
            .border_1()
            .border_color(palette.subtle_border)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(10.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(palette.muted)
                            .child("DÖNGÜ"),
                    )
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(palette.text)
                            .child(format!("{}/{}", self.cycle_focus.min(interval), interval)),
                    ),
            )
            .child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .gap(px(4.0))
                    .children(dots),
            )
            .child(div().text_xs().text_color(palette.muted).child(cycle_hint));

        // --- Sağ panel: günlük hedef ---
        let stats = crate::stats::compute_stats(&self.data);
        let daily_goal = self.settings.daily_goal.max(1);
        let today_count = stats.today_pomodoros;
        let goal_ratio = (today_count as f32 / daily_goal as f32).clamp(0.0, 1.0);
        let goal_reached = today_count >= daily_goal as usize;
        let remaining_goal = daily_goal as usize - today_count.min(daily_goal as usize);
        let goal_tone = if goal_reached {
            palette.short_accent
        } else {
            palette.focus_accent
        };

        let goal_card = div()
            .w_full()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .p(px(14.0))
            .rounded(px(18.0))
            .bg(palette.subtle_bg)
            .border_1()
            .border_color(palette.subtle_border)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(10.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(palette.muted)
                            .child("GÜNLÜK HEDEF"),
                    )
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(goal_tone)
                            .child(format!("{}/{}", today_count, daily_goal)),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_lg()
                            .font_weight(FontWeight::BOLD)
                            .child(crate::stats::format_duration(stats.today_secs)),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(palette.muted)
                            .child(if goal_reached {
                                "Tamamlandı".to_string()
                            } else {
                                format!("{} odak kaldı", remaining_goal)
                            }),
                    ),
            )
            .child(
                div()
                    .w_full()
                    .h(px(7.0))
                    .rounded_full()
                    .bg(palette.track)
                    .child(
                        div()
                            .h(px(7.0))
                            .rounded_full()
                            .bg(goal_tone)
                            .w(relative(goal_ratio)),
                    ),
            );

        let shortcuts_card = div()
            .w_full()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .p(px(14.0))
            .rounded(px(18.0))
            .bg(palette.subtle_bg)
            .border_1()
            .border_color(palette.subtle_border)
            .child(
                div()
                    .text_size(px(10.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(palette.muted)
                    .child("KISAYOLLAR"),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(
                        div()
                            .px(px(6.0))
                            .py(px(2.0))
                            .rounded(px(6.0))
                            .bg(palette.control_bg)
                            .border_1()
                            .border_color(palette.chip_border)
                            .text_size(px(10.0))
                            .font_weight(FontWeight::MEDIUM)
                            .child("Boşluk"),
                    )
                    .child(
                        div()
                            .text_size(px(11.0))
                            .text_color(palette.muted)
                            .child("Başlat / Duraklat"),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(
                        div()
                            .px(px(6.0))
                            .py(px(2.0))
                            .rounded(px(6.0))
                            .bg(palette.control_bg)
                            .border_1()
                            .border_color(palette.chip_border)
                            .text_size(px(10.0))
                            .font_weight(FontWeight::MEDIUM)
                            .child("R"),
                    )
                    .child(
                        div()
                            .text_size(px(11.0))
                            .text_color(palette.muted)
                            .child("Sıfırla"),
                    )
                    .child(
                        div()
                            .px(px(6.0))
                            .py(px(2.0))
                            .rounded(px(6.0))
                            .bg(palette.control_bg)
                            .border_1()
                            .border_color(palette.chip_border)
                            .text_size(px(10.0))
                            .font_weight(FontWeight::MEDIUM)
                            .child("S"),
                    )
                    .child(
                        div()
                            .text_size(px(11.0))
                            .text_color(palette.muted)
                            .child("Atla"),
                    ),
            );

        let right_panel = div()
            .w(px(238.0))
            .h_full()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(active_task_card)
            .child(cycle_card)
            .child(goal_card)
            .child(shortcuts_card);

        div()
            .w_full()
            .flex_1()
            .min_h(px(0.0))
            .flex()
            .gap(px(20.0))
            .child(left_column)
            .child(right_panel)
            .into_any_element()
    }

    fn render_theme_section(&self, cx: &mut Context<Self>) -> AnyElement {
        let palette = self.palette;
        let buttons = ThemeMode::ALL.into_iter().map(|mode| {
            let selected = self.settings.theme == mode;
            div()
                .id(SharedString::from(format!("theme-{}", mode.id())))
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .py(px(8.0))
                .rounded(px(10.0))
                .text_xs()
                .font_weight(if selected {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::MEDIUM
                })
                .cursor_pointer()
                .when(selected, |el| {
                    el.bg(palette.focus_accent).text_color(palette.on_accent())
                })
                .when(!selected, |el| {
                    el.bg(palette.control_bg)
                        .border_1()
                        .border_color(palette.chip_border)
                        .text_color(palette.muted)
                        .hover(move |style| {
                            style.bg(palette.control_hover).text_color(palette.text)
                        })
                })
                .on_click(cx.listener(move |this, _, _, cx| this.set_theme(mode, cx)))
                .child(mode.label())
        });

        div()
            .w_full()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .p(px(14.0))
            .rounded(px(18.0))
            .bg(palette.subtle_bg)
            .border_1()
            .border_color(palette.subtle_border)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(1.0))
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Görünüm"),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(palette.muted)
                            .child("Açık, koyu ya da sistem tercihi"),
                    ),
            )
            .child(div().w_full().flex().gap(px(6.0)).children(buttons))
            .into_any_element()
    }

    fn render_sound_section(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.settings.notifications || !self.settings.notification_sound {
            return None;
        }
        let palette = self.palette;
        let accent = palette.focus_accent;

        let buttons = NotificationSound::ALL.into_iter().map(|sound| {
            let selected = self.settings.sound_choice == sound;
            div()
                .id(SharedString::from(format!("sound-{}", sound.id())))
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .py(px(8.0))
                .rounded(px(10.0))
                .text_size(px(11.0))
                .font_weight(if selected {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::MEDIUM
                })
                .cursor_pointer()
                .when(selected, |el| el.bg(accent).text_color(palette.on_accent()))
                .when(!selected, |el| {
                    el.bg(palette.control_bg)
                        .border_1()
                        .border_color(palette.chip_border)
                        .text_color(palette.muted)
                        .hover(move |style| {
                            style.bg(palette.control_hover).text_color(palette.text)
                        })
                })
                .on_click(cx.listener(move |this, _, _, cx| this.set_sound_choice(sound, cx)))
                .child(sound.label())
        });

        let custom_row: Option<AnyElement> =
            if self.settings.sound_choice == NotificationSound::Custom {
                let path = self.settings.custom_sound_path.trim();
                let (hint, hint_color) = if path.is_empty() {
                    (
                        "Ses dosyasının tam yolunu yaz ve Enter'a bas.".to_string(),
                        palette.muted,
                    )
                } else if std::path::Path::new(path).is_file() {
                    (
                        "Dosya bulundu; bildirimlerde bu ses çalınacak.".to_string(),
                        palette.short_accent,
                    )
                } else {
                    (
                        "Dosya bulunamadı; yolu kontrol et.".to_string(),
                        palette.danger,
                    )
                };
                Some(
                    div()
                        .w_full()
                        .flex()
                        .flex_col()
                        .gap(px(6.0))
                        .child(self.sound_input.clone())
                        .child(div().text_xs().text_color(hint_color).child(hint))
                        .into_any_element(),
                )
            } else {
                None
            };

        Some(
            div()
                .w_full()
                .flex_shrink_0()
                .flex()
                .flex_col()
                .gap(px(10.0))
                .p(px(14.0))
                .rounded(px(18.0))
                .bg(palette.subtle_bg)
                .border_1()
                .border_color(palette.subtle_border)
                .child(
                    div()
                        .w_full()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(1.0))
                                .child(
                                    div()
                                        .text_sm()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .child("Bildirim sesi"),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(palette.muted)
                                        .child("Bildirimlerde çalacak ton"),
                                ),
                        )
                        .child(
                            div()
                                .id("preview-sound-btn")
                                .px(px(10.0))
                                .py(px(4.0))
                                .rounded(px(9.0))
                                .bg(palette.control_bg)
                                .border_1()
                                .border_color(palette.chip_border)
                                .text_xs()
                                .text_color(palette.muted)
                                .cursor_pointer()
                                .hover(move |style| {
                                    style.bg(palette.control_hover).text_color(palette.text)
                                })
                                .active(|style| style.opacity(0.75))
                                .on_click(cx.listener(|this, _, _, cx| this.preview_sound(cx)))
                                .child("Dinle"),
                        ),
                )
                .child(div().w_full().flex().gap(px(4.0)).children(buttons))
                .children(custom_row)
                .into_any_element(),
        )
    }

    fn render_settings(&self, cx: &mut Context<Self>) -> AnyElement {
        let palette = self.palette;
        let accent = self.phase.accent_hsla(&palette);

        let mut duration_rows = Vec::new();
        for kind in SettingKind::ALL {
            let (min, max) = kind.bounds();
            let current = kind.current(&self.settings);
            let can_dec = current > min;
            let can_inc = current < max;
            let row_accent: Hsla = kind.accent(&palette).into();
            let dec_color: Rgba = if can_dec { palette.text } else { palette.muted };
            let inc_color: Rgba = if can_inc { palette.text } else { palette.muted };

            let dec_button = div()
                .id(SharedString::from(format!("dec-{}", kind.id())))
                .size(px(26.0))
                .rounded(px(9.0))
                .flex()
                .items_center()
                .justify_center()
                .text_sm()
                .bg(palette.control_bg)
                .text_color(dec_color)
                .when(can_dec, |el| {
                    el.cursor_pointer()
                        .hover(move |style| style.bg(palette.control_hover))
                        .active(|style| style.opacity(0.7))
                })
                .when(!can_dec, |el| el.opacity(0.4))
                .on_click(cx.listener(move |this, _, _, cx| this.adjust_setting(kind, -1, cx)))
                .child("−");

            let inc_button = div()
                .id(SharedString::from(format!("inc-{}", kind.id())))
                .size(px(26.0))
                .rounded(px(9.0))
                .flex()
                .items_center()
                .justify_center()
                .text_sm()
                .bg(palette.control_bg)
                .text_color(inc_color)
                .when(can_inc, |el| {
                    el.cursor_pointer()
                        .hover(move |style| style.bg(palette.control_hover))
                        .active(|style| style.opacity(0.7))
                })
                .when(!can_inc, |el| el.opacity(0.4))
                .on_click(cx.listener(move |this, _, _, cx| this.adjust_setting(kind, 1, cx)))
                .child("+");

            duration_rows.push(
                div()
                    .w_full()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(10.0))
                    .px(px(12.0))
                    .py(px(10.0))
                    .rounded(px(14.0))
                    .bg(palette.subtle_bg)
                    .border_1()
                    .border_color(palette.subtle_border)
                    .child(
                        div()
                            .min_w(px(0.0))
                            .flex_1()
                            .flex()
                            .flex_col()
                            .gap(px(1.0))
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(kind.title()),
                            )
                            .child(div().text_xs().text_color(palette.muted).child(kind.hint())),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(dec_button)
                            .child(
                                div()
                                    .min_w(px(64.0))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_sm()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(row_accent)
                                    .child(format!("{} {}", current, kind.unit())),
                            )
                            .child(inc_button),
                    ),
            );
        }

        let left_column = div()
            .flex_1()
            .min_w(px(0.0))
            .flex_shrink_0()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(1.0))
                    .pb(px(2.0))
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Süreler"),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(palette.muted)
                            .child("Seans ve mola uzunlukları"),
                    ),
            )
            .children(duration_rows);

        let mut toggle_rows = Vec::new();
        for kind in ToggleKind::ALL {
            let enabled = kind.enabled(&self.settings);
            let on = kind.current(&self.settings);

            let switch = div()
                .id(SharedString::from(format!("switch-{}", kind.id())))
                .w(px(40.0))
                .h(px(22.0))
                .p(px(3.0))
                .rounded_full()
                .flex()
                .items_center()
                .bg(if on {
                    accent
                } else {
                    palette.switch_off.into()
                })
                .when(on, |el| el.justify_end())
                .when(!on, |el| el.justify_start())
                .when(enabled, |el| el.cursor_pointer())
                .on_click(cx.listener(move |this, _, _, cx| this.toggle_bool(kind, cx)))
                .child(div().size(px(16.0)).rounded_full().bg(if on {
                    palette.on_accent()
                } else {
                    palette.muted
                }));

            let mut right = div().flex().flex_shrink_0().items_center().gap(px(6.0));
            if kind == ToggleKind::Notifications && self.settings.notifications {
                right = right.child(
                    div()
                        .id("test-notification-btn")
                        .px(px(8.0))
                        .py(px(4.0))
                        .rounded(px(9.0))
                        .bg(palette.control_bg)
                        .border_1()
                        .border_color(palette.chip_border)
                        .text_xs()
                        .text_color(palette.muted)
                        .cursor_pointer()
                        .hover(move |style| {
                            style.bg(palette.control_hover).text_color(palette.text)
                        })
                        .active(|style| style.opacity(0.75))
                        .on_click(cx.listener(|this, _, _, cx| this.test_notification(cx)))
                        .child("Test et"),
                );
            }
            right = right.child(switch);

            toggle_rows.push(
                div()
                    .w_full()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .px(px(12.0))
                    .py(px(10.0))
                    .rounded(px(14.0))
                    .bg(palette.subtle_bg)
                    .border_1()
                    .border_color(palette.subtle_border)
                    .when(!enabled, |el| el.opacity(0.55))
                    .child(
                        div()
                            .min_w(px(0.0))
                            .flex_1()
                            .flex()
                            .flex_col()
                            .gap(px(1.0))
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(kind.title()),
                            )
                            .child(div().text_xs().text_color(palette.muted).child(kind.hint())),
                    )
                    .child(right),
            );
        }

        let mut right_column = div()
            .flex_1()
            .min_w(px(0.0))
            .flex_shrink_0()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(self.render_theme_section(cx))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(1.0))
                    .pt(px(4.0))
                    .pb(px(2.0))
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Davranış"),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(palette.muted)
                            .child("Otomatik başlatma ve bildirimler"),
                    ),
            )
            .children(toggle_rows);
        if let Some(sound) = self.render_sound_section(cx) {
            right_column = right_column.child(sound);
        }

        let body = div()
            .id("settings-scroll")
            .w_full()
            .flex_1()
            .min_h(px(0.0))
            .flex()
            .flex_col()
            .overflow_y_scroll()
            .pr(px(4.0))
            .child(
                div()
                    .w_full()
                    .flex_shrink_0()
                    .flex()
                    .gap(px(16.0))
                    .child(left_column)
                    .child(right_column),
            );

        let reset_button = div()
            .id("reset-settings-btn")
            .flex()
            .items_center()
            .justify_center()
            .px(px(12.0))
            .py(px(7.0))
            .rounded(px(10.0))
            .bg(palette.control_bg)
            .border_1()
            .border_color(palette.chip_border)
            .text_xs()
            .font_weight(FontWeight::MEDIUM)
            .text_color(palette.text)
            .cursor_pointer()
            .hover(move |style| style.bg(palette.control_hover))
            .active(|style| style.opacity(0.75))
            .on_click(cx.listener(|this, _, _, cx| this.reset_settings(cx)))
            .child("Varsayılanlara dön");

        let close_button = div()
            .id("close-settings-btn")
            .flex()
            .items_center()
            .justify_center()
            .px(px(14.0))
            .py(px(7.0))
            .rounded(px(10.0))
            .bg(palette.focus_accent)
            .text_xs()
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(palette.on_accent())
            .cursor_pointer()
            .hover(|style| style.opacity(0.9))
            .active(|style| style.opacity(0.75))
            .on_click(cx.listener(|this, _, window, cx| this.close_settings(window, cx)))
            .child("Kapat");

        let footer = div()
            .w_full()
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(12.0))
            .pt(px(4.0))
            .child(
                div()
                    .text_xs()
                    .text_color(palette.hint)
                    .child("Değişiklikler otomatik kaydedilir."),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(reset_button)
                    .child(close_button),
            );

        div()
            .w_full()
            .flex_1()
            .min_h(px(0.0))
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(body)
            .child(footer)
            .into_any_element()
    }
}

fn sound_for_settings(settings: &Settings) -> (Option<&'static str>, Option<String>) {
    if !settings.notification_sound {
        return (None, None);
    }
    match settings.sound_choice {
        NotificationSound::Custom => {
            let path = settings.custom_sound_path.trim().to_string();
            if path.is_empty() {
                // Özel dosya seçilmemişse varsayılan bildirim sesine düş.
                (Some("complete"), None)
            } else {
                (None, Some(path))
            }
        }
        other => (other.sound_name(), None),
    }
}

fn play_sound_file(path: &str) {
    let path = path.trim();
    if path.is_empty() {
        return;
    }
    if !std::path::Path::new(path).is_file() {
        eprintln!("pomodoro: ses dosyası bulunamadı: {path}");
        return;
    }

    // Yaygın Linux ses çalıcılarını sırayla dene (ek bağımlılık olmadan).
    let candidates: [(&str, &[&str]); 5] = [
        ("pw-play", &[]),
        ("paplay", &[]),
        ("ffplay", &["-nodisp", "-autoexit", "-loglevel", "quiet"]),
        ("mpv", &["--no-video", "--really-quiet"]),
        ("aplay", &["-q"]),
    ];

    for (program, args) in candidates {
        match std::process::Command::new(program)
            .args(args)
            .arg(path)
            .spawn()
        {
            Ok(mut child) => {
                let _ = child.wait();
                return;
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => continue,
            Err(_) => continue,
        }
    }
    eprintln!("pomodoro: '{path}' çalmak için pw-play/paplay/ffplay/mpv/aplay bulunamadı");
}

fn send_notification(
    summary: &str,
    body: &str,
    sound_name: Option<&'static str>,
    custom_sound: Option<String>,
    events_tx: Sender<AppEvent>,
) {
    let summary = summary.to_owned();
    let body = body.to_owned();
    std::thread::spawn(move || {
        let mut notification = Notification::new();
        notification
            .appname("Pomodoro")
            .summary(&summary)
            .body(&body)
            .icon("pomodoro")
            .timeout(Timeout::Milliseconds(6000))
            .action("default", "Pencereyi aç");
        if let Some(name) = sound_name {
            notification.sound_name(name);
        }
        if let Some(path) = custom_sound {
            std::thread::spawn(move || play_sound_file(&path));
        }
        if let Ok(handle) = notification.show() {
            handle.wait_for_action(|action| {
                if action == "default" {
                    let _ = events_tx.try_send(AppEvent::ShowWindow);
                }
            });
        }
    });
}

impl Render for Pomodoro {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.refocus_pending {
            self.refocus_pending = false;
            window.focus(&self.focus_handle, cx);
        }
        let palette = self.palette;
        let content = if self.show_settings {
            self.render_settings(cx)
        } else {
            match self.view {
                View::Timer => self.render_timer(cx),
                View::Tasks => self.render_tasks(cx),
                View::Stats => self.render_stats(cx),
            }
        };

        div()
            .id("pomodoro-root")
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(Self::on_toggle_action))
            .on_action(cx.listener(Self::on_reset_action))
            .on_action(cx.listener(Self::on_skip_action))
            .on_action(cx.listener(Self::on_focus_task_input_action))
            .on_action(cx.listener(Self::on_toggle_settings_action))
            .on_action(cx.listener(Self::on_close_settings_action))
            .on_action(cx.listener(Self::on_quit_action))
            .size_full()
            .flex()
            .bg(palette.bg)
            .text_color(palette.text)
            .p(px(14.0))
            .gap(px(14.0))
            .child(self.render_sidebar(cx))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .h_full()
                    .flex()
                    .flex_col()
                    .gap(px(14.0))
                    .child(self.render_topbar())
                    // Ana içerik kartı
                    .child(
                        div()
                            .w_full()
                            .flex_1()
                            .min_h(px(0.0))
                            .flex()
                            .flex_col()
                            .p(px(20.0))
                            .rounded(px(24.0))
                            .overflow_hidden()
                            .bg(palette.panel)
                            .border_1()
                            .border_color(palette.panel_border)
                            .shadow(vec![
                                BoxShadow::new(px(0.0), px(18.0), palette.shadow)
                                    .blur_radius(px(40.0)),
                            ])
                            .child(content),
                    )
                    // Alt ipucu
                    .child(
                        div()
                            .w_full()
                            .flex_shrink_0()
                            .flex()
                            .justify_center()
                            .text_size(px(11.0))
                            .text_color(palette.hint)
                            .child("Boşluk: başlat/duraklat · R: sıfırla · S: atla · T: görev ekle · Ctrl+,: ayarlar"),
                    ),
            )
    }
}

fn arc_path(center: gpui::Point<Pixels>, radius: f32, start: f32, end: f32) -> Option<Path> {
    let mut builder =
        PathBuilder::stroke(px(RING_STROKE)).with_style(PathStyle::Stroke(StrokeOptions {
            line_width: RING_STROKE,
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Default::default()
        }));

    let sweep = end - start;
    let steps = ((sweep.abs() * radius / 2.0).ceil() as usize).max(2);
    let cx = center.x.as_f32();
    let cy = center.y.as_f32();

    for i in 0..=steps {
        let t = start + sweep * (i as f32 / steps as f32);
        let p = point(px(cx + radius * t.cos()), px(cy + radius * t.sin()));
        if i == 0 {
            builder.move_to(p);
        } else {
            builder.line_to(p);
        }
    }

    builder.build().ok()
}

const BUS_NAME: &str = "org.pomodoro";
const CONTROL_PATH: &str = "/org/pomodoro/Control";
const CONTROL_INTERFACE: &str = "org.pomodoro.Control";
const SNI_PATH: &str = "/StatusNotifierItem";
const MENU_PATH: &str = "/MenuBar";
const MENU_INTERFACE: &str = "com.canonical.dbusmenu";

const MENU_ID_SHOW: i32 = 1;
const MENU_ID_TOGGLE: i32 = 2;
const MENU_ID_SKIP: i32 = 3;
const MENU_ID_RESET: i32 = 4;
const MENU_ID_SEPARATOR: i32 = 5;
const MENU_ID_QUIT: i32 = 6;

type MenuProperties = HashMap<String, OwnedVariant>;
type MenuLayout = (i32, MenuProperties, Vec<OwnedVariant>);

struct MenuState {
    revision: u32,
    tray: TraySnapshot,
}

fn lock_menu_state(shared: &Arc<Mutex<MenuState>>) -> std::sync::MutexGuard<'_, MenuState> {
    shared
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn menu_string(value: &str) -> OwnedVariant {
    OwnedVariant::from(Str::from(value.to_owned()))
}

fn add_menu_item_props(props: &mut MenuProperties, label: &str) {
    props.insert("label".to_owned(), menu_string(label));
    props.insert("enabled".to_owned(), OwnedVariant::from(true));
    props.insert("visible".to_owned(), OwnedVariant::from(true));
}

fn menu_props_for_id(id: i32, snapshot: &TraySnapshot) -> Option<MenuProperties> {
    let mut props = MenuProperties::new();
    match id {
        0 => {
            props.insert("children-display".to_owned(), menu_string("submenu"));
        }
        MENU_ID_SHOW => add_menu_item_props(&mut props, "Pencereyi Göster"),
        MENU_ID_TOGGLE => add_menu_item_props(
            &mut props,
            if snapshot.running {
                "Duraklat"
            } else {
                "Başlat"
            },
        ),
        MENU_ID_SKIP => add_menu_item_props(&mut props, "Atla"),
        MENU_ID_RESET => add_menu_item_props(&mut props, "Sıfırla"),
        MENU_ID_SEPARATOR => {
            props.insert("type".to_owned(), menu_string("separator"));
            props.insert("visible".to_owned(), OwnedVariant::from(true));
        }
        MENU_ID_QUIT => add_menu_item_props(&mut props, "Çıkış"),
        _ => return None,
    }
    Some(props)
}

fn filter_menu_props(mut props: MenuProperties, property_names: &[String]) -> MenuProperties {
    if !property_names.is_empty() {
        props.retain(|name, _| property_names.iter().any(|requested| requested == name));
    }
    props
}

fn menu_child_variant(id: i32, props: MenuProperties) -> OwnedVariant {
    let node: MenuLayout = (id, props, Vec::new());
    OwnedVariant::try_from(Variant::new(node)).expect("geçerli dbusmenu düğümü")
}

fn build_menu_layout(
    snapshot: &TraySnapshot,
    parent_id: i32,
    recursion_depth: i32,
    property_names: &[String],
) -> MenuLayout {
    if parent_id != 0 {
        return (parent_id, MenuProperties::new(), Vec::new());
    }

    let root_props = filter_menu_props(
        menu_props_for_id(0, snapshot).unwrap_or_default(),
        property_names,
    );
    let mut children = Vec::new();
    if recursion_depth != 0 {
        for id in [
            MENU_ID_SHOW,
            MENU_ID_TOGGLE,
            MENU_ID_SKIP,
            MENU_ID_RESET,
            MENU_ID_SEPARATOR,
            MENU_ID_QUIT,
        ] {
            let props = filter_menu_props(
                menu_props_for_id(id, snapshot).unwrap_or_default(),
                property_names,
            );
            children.push(menu_child_variant(id, props));
        }
    }
    (0, root_props, children)
}

struct StatusNotifierItem {
    shared: Arc<Mutex<MenuState>>,
    events_tx: Sender<AppEvent>,
}

#[interface(name = "org.kde.StatusNotifierItem")]
impl StatusNotifierItem {
    #[zbus(property)]
    fn category(&self) -> String {
        "ApplicationStatus".to_owned()
    }

    #[zbus(property)]
    fn id(&self) -> String {
        "pomodoro".to_owned()
    }

    #[zbus(property)]
    fn title(&self) -> String {
        "Pomodoro".to_owned()
    }

    #[zbus(property)]
    fn status(&self) -> String {
        "Active".to_owned()
    }

    #[zbus(property)]
    fn window_id(&self) -> i32 {
        0
    }

    #[zbus(property)]
    fn icon_name(&self) -> String {
        "pomodoro".to_owned()
    }

    #[zbus(property)]
    fn icon_pixmap(&self) -> Vec<(i32, i32, Vec<u8>)> {
        Vec::new()
    }

    #[zbus(property)]
    fn overlay_icon_name(&self) -> String {
        String::new()
    }

    #[zbus(property)]
    fn overlay_icon_pixmap(&self) -> Vec<(i32, i32, Vec<u8>)> {
        Vec::new()
    }

    #[zbus(property)]
    fn attention_icon_name(&self) -> String {
        String::new()
    }

    #[zbus(property)]
    fn attention_icon_pixmap(&self) -> Vec<(i32, i32, Vec<u8>)> {
        Vec::new()
    }

    #[zbus(property)]
    fn attention_movie_name(&self) -> String {
        String::new()
    }

    #[zbus(property)]
    fn tool_tip(&self) -> (String, Vec<(i32, i32, Vec<u8>)>, String, String) {
        let snapshot = lock_menu_state(&self.shared).tray.clone();
        (
            "pomodoro".to_owned(),
            Vec::new(),
            "Pomodoro".to_owned(),
            format!("{} · {}", snapshot.phase_label, snapshot.time_label),
        )
    }

    #[zbus(property)]
    fn item_is_menu(&self) -> bool {
        false
    }

    #[zbus(property)]
    fn menu(&self) -> OwnedObjectPath {
        OwnedObjectPath::try_from(MENU_PATH).expect("geçerli menü yolu")
    }

    fn context_menu(&self, x: i32, y: i32) {
        let _ = (x, y);
    }

    fn activate(&self, x: i32, y: i32) {
        let _ = (x, y);
        let _ = self.events_tx.try_send(AppEvent::ShowWindow);
    }

    fn secondary_activate(&self, x: i32, y: i32) {
        let _ = (x, y);
        let _ = self.events_tx.try_send(AppEvent::ShowWindow);
    }

    fn scroll(&self, delta: i32, orientation: String) {
        let _ = (delta, orientation);
    }
}

struct DbusMenu {
    shared: Arc<Mutex<MenuState>>,
    events_tx: Sender<AppEvent>,
}

impl DbusMenu {
    fn dispatch_menu_event(&self, id: i32) {
        let event = match id {
            MENU_ID_SHOW => Some(AppEvent::ShowWindow),
            MENU_ID_TOGGLE => Some(AppEvent::ToggleTimer),
            MENU_ID_SKIP => Some(AppEvent::SkipPhase),
            MENU_ID_RESET => Some(AppEvent::ResetTimer),
            MENU_ID_QUIT => Some(AppEvent::Quit),
            _ => None,
        };
        if let Some(event) = event {
            let _ = self.events_tx.try_send(event);
        }
    }
}

#[interface(name = "com.canonical.dbusmenu")]
impl DbusMenu {
    #[zbus(property)]
    fn version(&self) -> u32 {
        3
    }

    #[zbus(property)]
    fn text_direction(&self) -> String {
        "ltr".to_owned()
    }

    #[zbus(property)]
    fn status(&self) -> String {
        "normal".to_owned()
    }

    fn get_layout(
        &self,
        parent_id: i32,
        recursion_depth: i32,
        property_names: Vec<String>,
    ) -> (u32, MenuLayout) {
        let state = lock_menu_state(&self.shared);
        let layout = build_menu_layout(&state.tray, parent_id, recursion_depth, &property_names);
        (state.revision, layout)
    }

    fn get_group_properties(
        &self,
        ids: Vec<i32>,
        property_names: Vec<String>,
    ) -> Vec<(i32, MenuProperties)> {
        let snapshot = lock_menu_state(&self.shared).tray.clone();
        let ids = if ids.is_empty() {
            vec![
                0,
                MENU_ID_SHOW,
                MENU_ID_TOGGLE,
                MENU_ID_SKIP,
                MENU_ID_RESET,
                MENU_ID_SEPARATOR,
                MENU_ID_QUIT,
            ]
        } else {
            ids
        };
        ids.into_iter()
            .filter_map(|id| {
                let props = menu_props_for_id(id, &snapshot)?;
                Some((id, filter_menu_props(props, &property_names)))
            })
            .collect()
    }

    fn get_property(&self, id: i32, name: String) -> zbus::fdo::Result<OwnedVariant> {
        let snapshot = lock_menu_state(&self.shared).tray.clone();
        menu_props_for_id(id, &snapshot)
            .and_then(|props| props.get(&name).cloned())
            .ok_or_else(|| zbus::fdo::Error::UnknownProperty(name))
    }

    fn event(&self, id: i32, event_id: String, data: OwnedVariant, timestamp: u32) {
        let _ = (data, timestamp);
        if event_id == "clicked" {
            self.dispatch_menu_event(id);
        }
    }

    fn event_group(&self, events: Vec<(i32, String, OwnedVariant, u32)>) {
        for (id, event_id, _data, _timestamp) in events {
            if event_id == "clicked" {
                self.dispatch_menu_event(id);
            }
        }
    }

    fn about_to_show(&self, id: i32) -> bool {
        let _ = id;
        false
    }

    fn about_to_show_group(&self, ids: Vec<i32>) -> (Vec<i32>, Vec<i32>) {
        let _ = ids;
        (Vec::new(), Vec::new())
    }
}

struct Control {
    events_tx: Sender<AppEvent>,
}

#[interface(name = "org.pomodoro.Control")]
impl Control {
    fn show_window(&self) {
        let _ = self.events_tx.try_send(AppEvent::ShowWindow);
    }
}

enum InstanceSetup {
    Primary(Option<Sender<TrayCommand>>),
    Secondary,
}

fn notify_primary_instance(conn: &Connection) {
    for attempt in 0..25 {
        let result = zbus::block_on(conn.call_method(
            Some(BUS_NAME),
            CONTROL_PATH,
            Some(CONTROL_INTERFACE),
            "ShowWindow",
            &(),
        ));
        if result.is_ok() {
            return;
        }
        if attempt + 1 < 25 {
            std::thread::sleep(Duration::from_millis(80));
        }
    }
}

fn setup_tray(
    conn: Connection,
    events_tx: Sender<AppEvent>,
    initial: TraySnapshot,
) -> Option<Sender<TrayCommand>> {
    let (tray_tx, tray_rx) = async_channel::unbounded::<TrayCommand>();
    let shared = Arc::new(Mutex::new(MenuState {
        revision: 1,
        tray: initial,
    }));
    let sni = StatusNotifierItem {
        shared: shared.clone(),
        events_tx: events_tx.clone(),
    };
    let menu = DbusMenu {
        shared: shared.clone(),
        events_tx: events_tx.clone(),
    };
    let control = Control { events_tx };

    let registered = zbus::block_on(async {
        if let Err(err) = conn.object_server().at(SNI_PATH, sni).await {
            eprintln!("pomodoro: StatusNotifierItem kaydı başarısız: {err}");
            return false;
        }
        if let Err(err) = conn.object_server().at(MENU_PATH, menu).await {
            eprintln!("pomodoro: dbusmenu kaydı başarısız: {err}");
            return false;
        }
        if let Err(err) = conn.object_server().at(CONTROL_PATH, control).await {
            eprintln!("pomodoro: kontrol arayüzü kaydı başarısız: {err}");
            return false;
        }
        if let Err(err) = conn
            .call_method(
                Some("org.kde.StatusNotifierWatcher"),
                "/StatusNotifierWatcher",
                Some("org.kde.StatusNotifierWatcher"),
                "RegisterStatusNotifierItem",
                &(BUS_NAME,),
            )
            .await
        {
            eprintln!("pomodoro: sistem tepsisine kayıt başarısız: {err}");
        }
        true
    });

    if !registered {
        let _ = zbus::block_on(conn.release_name(BUS_NAME));
        return None;
    }

    std::thread::spawn(move || {
        zbus::block_on(async move {
            while let Ok(TrayCommand::Update(snapshot)) = tray_rx.recv().await {
                let revision = {
                    let mut state = lock_menu_state(&shared);
                    let menu_changed = state.tray.running != snapshot.running;
                    state.tray = snapshot;
                    if menu_changed {
                        state.revision = state.revision.wrapping_add(1).max(1);
                        Some(state.revision)
                    } else {
                        None
                    }
                };
                if let Some(revision) = revision {
                    let _ = conn
                        .emit_signal(
                            None::<&str>,
                            MENU_PATH,
                            MENU_INTERFACE,
                            "LayoutUpdated",
                            &(revision, 0i32),
                        )
                        .await;
                }
            }
        });
    });

    Some(tray_tx)
}

fn setup_background(events_tx: Sender<AppEvent>, initial: TraySnapshot) -> InstanceSetup {
    let Ok(conn) = zbus::block_on(Connection::session()) else {
        return InstanceSetup::Primary(None);
    };

    // Nesne sunucusunu isim talebinden önce başlat ki ikinci örnekten gelen erken
    // çağrılar beklemeden hata alsın.
    let _ = conn.object_server();

    match zbus::block_on(conn.request_name_with_flags(BUS_NAME, RequestNameFlags::DO_NOT_QUEUE)) {
        Ok(RequestNameReply::PrimaryOwner) | Ok(RequestNameReply::AlreadyOwner) => {
            let tray_tx = setup_tray(conn, events_tx, initial);
            InstanceSetup::Primary(tray_tx)
        }
        Ok(RequestNameReply::Exists) | Ok(RequestNameReply::InQueue) => {
            notify_primary_instance(&conn);
            InstanceSetup::Secondary
        }
        // zbus, DO_NOT_QUEUE ile alınan "Exists" yanıtını NameTaken hatasına çevirir.
        Err(zbus::Error::NameTaken) => {
            notify_primary_instance(&conn);
            InstanceSetup::Secondary
        }
        Err(err) => {
            eprintln!(
                "pomodoro: D-Bus oturumu kullanılamıyor, arka plan özellikleri kapalı: {err}"
            );
            InstanceSetup::Primary(None)
        }
    }
}

fn pomodoro_window_options(cx: &App) -> WindowOptions {
    let bounds = Bounds::centered(None, size(px(1000.0), px(680.0)), cx);
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        titlebar: Some(TitlebarOptions {
            title: Some("Pomodoro".into()),
            ..Default::default()
        }),
        app_id: Some("pomodoro".to_string()),
        window_min_size: Some(size(px(880.0), px(640.0))),
        ..Default::default()
    }
}

fn main() {
    let settings = Settings::load();
    let (events_tx, events_rx) = async_channel::unbounded::<AppEvent>();
    let initial_time = settings.duration(Phase::Focus).as_secs();
    let initial_snapshot = TraySnapshot {
        running: false,
        phase_label: Phase::Focus.label().to_owned(),
        time_label: format!("{:02}:{:02}", initial_time / 60, initial_time % 60),
    };

    let tray_tx = match setup_background(events_tx.clone(), initial_snapshot) {
        InstanceSetup::Secondary => return,
        InstanceSetup::Primary(tray_tx) => tray_tx,
    };

    application()
        .with_quit_mode(QuitMode::Explicit)
        .run(move |cx: &mut App| {
            shortcuts::bind_keys(cx);

            let pomodoro = cx.new(move |cx| Pomodoro::new(cx, settings, events_tx, tray_tx));
            cx.set_global(AppState {
                pomodoro: pomodoro.clone(),
            });

            cx.spawn(async move |cx: &mut AsyncApp| {
                while let Ok(event) = events_rx.recv().await {
                    match event {
                        AppEvent::ShowWindow => {
                            let existing = cx.update(|cx| cx.windows().into_iter().next());
                            if let Some(window) = existing {
                                let focus_handle = cx.update(|cx| {
                                    cx.global::<AppState>()
                                        .pomodoro
                                        .read(cx)
                                        .focus_handle
                                        .clone()
                                });
                                cx.update(|cx| {
                                    let _ = window.update(cx, |_, window, cx| {
                                        window.focus(&focus_handle, cx);
                                        window.activate_window();
                                    });
                                    cx.activate(true);
                                });
                            } else {
                                let focus_entity =
                                    cx.update(|cx| cx.global::<AppState>().pomodoro.clone());
                                let options = cx.update(|cx| pomodoro_window_options(cx));
                                match cx
                                    .open_window(options, move |window, cx| {
                                        let focus_handle =
                                            focus_entity.read(cx).focus_handle.clone();
                                        window.focus(&focus_handle, cx);
                                        focus_entity
                                    })
                                    .await
                                {
                                    Ok(_) => {
                                        cx.update(|cx| cx.activate(true));
                                    }
                                    Err(err) => {
                                        eprintln!("pomodoro: pencere açılamadı: {err}");
                                    }
                                }
                            }
                        }
                        AppEvent::ToggleTimer => {
                            cx.update(|cx| {
                                let pomodoro = cx.global::<AppState>().pomodoro.clone();
                                pomodoro.update(cx, |this, cx| this.toggle(cx));
                            });
                        }
                        AppEvent::ResetTimer => {
                            cx.update(|cx| {
                                let pomodoro = cx.global::<AppState>().pomodoro.clone();
                                pomodoro.update(cx, |this, cx| this.reset(cx));
                            });
                        }
                        AppEvent::SkipPhase => {
                            cx.update(|cx| {
                                let pomodoro = cx.global::<AppState>().pomodoro.clone();
                                pomodoro.update(cx, |this, cx| this.skip_phase(cx));
                            });
                        }
                        AppEvent::Quit => {
                            cx.update(|cx| cx.quit());
                        }
                    }
                }
            })
            .detach();

            let focus_entity = pomodoro.clone();
            let options = pomodoro_window_options(cx);
            cx.open_window(options, move |window, cx| {
                let focus_handle = focus_entity.read(cx).focus_handle.clone();
                window.focus(&focus_handle, cx);
                focus_entity
            })
            .detach_and_log_err(cx);

            cx.activate(true);
        });
}
