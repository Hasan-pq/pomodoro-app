//! Görev yönetimi: görev ekleme / düzenleme / silme / tamamlama,
//! tahmini pomodoro sayısı, aktif görev seçimi ve görev listesi arayüzü.
//!
//! Aktif görev seçiliyken tamamlanan her odak oturumu `record_focus_session`
//! içinde ilgili görevin `completed` sayacına eklenir.

use gpui::{
    AnyElement, Context, FontWeight, Pixels, Point, Render, SharedString, Window, div, prelude::*,
    px, relative,
};

use crate::models::{MAX_ESTIMATE, SessionRecord, TaskItem, now_unix};
use crate::theme::Palette;
use crate::{Pomodoro, TaskFilter, storage};

/// Sürükle-bırak sırasında taşınan görev bilgisi.
#[derive(Clone)]
struct TaskDrag {
    id: u64,
    title: String,
}

/// Sürüklenen görevin imleç altında görünen küçük önizlemesi.
struct TaskDragPreview {
    title: String,
    palette: Palette,
    position: Point<Pixels>,
}

impl Render for TaskDragPreview {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .pl(self.position.x - px(90.0))
            .pt(self.position.y - px(18.0))
            .child(
                div()
                    .px(px(12.0))
                    .py(px(7.0))
                    .rounded(px(10.0))
                    .bg(self.palette.focus_accent)
                    .text_color(self.palette.on_accent())
                    .text_xs()
                    .font_weight(FontWeight::SEMIBOLD)
                    .shadow(vec![
                        gpui::BoxShadow::new(
                            px(0.0),
                            px(6.0),
                            self.palette.focus_accent.opacity(0.3).into(),
                        )
                        .blur_radius(px(14.0)),
                    ])
                    .child(self.title.clone()),
            )
    }
}

impl Pomodoro {
    // ------------------------------------------------------------------
    // Veri işlemleri
    // ------------------------------------------------------------------

    pub(crate) fn add_task(&mut self, title: String) {
        let title = title.trim().to_string();
        if title.is_empty() {
            return;
        }
        let id = self.data.next_task_id.max(1);
        let estimate = self.task_estimate.clamp(1, MAX_ESTIMATE);
        let task = TaskItem::new(id, title, estimate, now_unix());
        self.data.tasks.push(task);
        self.data.next_task_id = id + 1;
        self.task_estimate = 1;
        self.persist();
    }

    pub(crate) fn toggle_task_done(&mut self, id: u64) {
        let mut became_done = false;
        if let Some(task) = self.data.tasks.iter_mut().find(|task| task.id == id) {
            task.done = !task.done;
            task.completed_at = task.done.then(now_unix);
            became_done = task.done;
        }
        if became_done && self.data.active_task_id == Some(id) {
            self.data.active_task_id = None;
        }
        self.persist();
    }

    pub(crate) fn delete_task(&mut self, id: u64) {
        self.data.tasks.retain(|task| task.id != id);
        if self.data.active_task_id == Some(id) {
            self.data.active_task_id = None;
        }
        if self.editing_task == Some(id) {
            self.editing_task = None;
            self.refocus_pending = true;
        }
        self.persist();
    }

    pub(crate) fn set_active_task(&mut self, id: u64) {
        if self.data.active_task_id == Some(id) {
            self.data.active_task_id = None;
        } else {
            let can_activate = self.data.task(id).is_some_and(|task| !task.done);
            if !can_activate {
                return;
            }
            self.data.active_task_id = Some(id);
        }
        self.persist();
    }

    pub(crate) fn set_task_filter(&mut self, filter: TaskFilter, cx: &mut Context<Self>) {
        if self.task_filter != filter {
            self.task_filter = filter;
            cx.notify();
        }
    }

    /// Sürüklenen görevi hedef görevin önüne taşır ve kalıcı hale getirir.
    pub(crate) fn reorder_task(&mut self, dragged_id: u64, target_id: u64) {
        if dragged_id == target_id {
            return;
        }
        let Some(from) = self
            .data
            .tasks
            .iter()
            .position(|task| task.id == dragged_id)
        else {
            return;
        };
        let Some(to) = self.data.tasks.iter().position(|task| task.id == target_id) else {
            return;
        };
        let task = self.data.tasks.remove(from);
        let insert_at = if from < to { to - 1 } else { to };
        self.data.tasks.insert(insert_at, task);
        self.persist();
    }

    /// Aktif filtreye göre görünen görevleri sıralı döner:
    /// aktif görev en üstte, sonra bitmemişler, en sonda tamamlananlar.
    fn visible_tasks(&self) -> Vec<TaskItem> {
        let mut tasks: Vec<TaskItem> = self
            .data
            .tasks
            .iter()
            .filter(|task| match self.task_filter {
                TaskFilter::All => true,
                TaskFilter::Active => !task.done,
                TaskFilter::Done => task.done,
            })
            .cloned()
            .collect();
        tasks.sort_by_key(|task| {
            let active = !task.done && self.data.active_task_id == Some(task.id);
            let active_rank = if active { 0u8 } else { 1u8 };
            let done_rank = if task.done { 1u8 } else { 0u8 };
            (active_rank, done_rank)
        });
        tasks
    }

    pub(crate) fn adjust_task_estimate(&mut self, delta: i32, cx: &mut Context<Self>) {
        let next = (self.task_estimate as i32 + delta).clamp(1, MAX_ESTIMATE as i32) as u32;
        if next != self.task_estimate {
            self.task_estimate = next;
            cx.notify();
        }
    }

    pub(crate) fn adjust_edit_estimate(&mut self, delta: i32, cx: &mut Context<Self>) {
        let next = (self.edit_estimate as i32 + delta).clamp(1, MAX_ESTIMATE as i32) as u32;
        if next != self.edit_estimate {
            self.edit_estimate = next;
            cx.notify();
        }
    }

    pub(crate) fn begin_edit(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(task) = self.data.task(id).cloned() else {
            return;
        };
        self.editing_task = Some(id);
        self.edit_estimate = task.estimated.clamp(1, MAX_ESTIMATE);
        self.edit_input
            .update(cx, |input, cx| input.set_content(task.title, window, cx));
        let handle = self.edit_input.read(cx).handle(cx);
        window.focus(&handle, cx);
        cx.notify();
    }

    pub(crate) fn cancel_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.editing_task.take().is_some() {
            self.edit_input
                .update(cx, |input, cx| input.reset(window, cx));
        }
        window.focus(&self.focus_handle, cx);
        cx.notify();
    }

    pub(crate) fn save_edit(&mut self, title: String) {
        let title = title.trim().to_string();
        if title.is_empty() {
            return;
        }
        let Some(id) = self.editing_task else {
            return;
        };
        if let Some(task) = self.data.tasks.iter_mut().find(|task| task.id == id) {
            task.title = title;
            task.estimated = self.edit_estimate.clamp(1, MAX_ESTIMATE);
        }
        self.editing_task = None;
        // Enter ile kaydedildiğinde düzenleme alanı ağaçtan kalkar; odağı köke
        // geri ver ki klavye kısayolları çalışmaya devam etsin.
        self.refocus_pending = true;
        self.persist();
    }

    /// Tamamlanan bir odak oturumunu geçmişe ekler ve aktif görevin
    /// tamamlanan pomodoro sayacını artırır. `complete_phase` içinden çağrılır.
    pub(crate) fn record_focus_session(&mut self, duration_secs: u64) {
        let active_id = self
            .data
            .active_task_id
            .filter(|id| self.data.task(*id).is_some_and(|task| !task.done));

        let id = self.data.next_session_id.max(1);
        let now = now_unix();
        self.data.sessions.push(SessionRecord {
            id,
            task_id: active_id,
            phase: "focus".to_string(),
            started_at: now.saturating_sub(duration_secs),
            duration_secs,
            completed: true,
        });
        self.data.next_session_id = id + 1;

        if let Some(task_id) = active_id
            && let Some(task) = self.data.tasks.iter_mut().find(|task| task.id == task_id)
        {
            task.completed = task.completed.saturating_add(1);
        }

        self.persist();
    }

    pub(crate) fn persist(&self) {
        if let Err(err) = storage::save_data(&self.data) {
            eprintln!("pomodoro: veri kaydedilemedi: {err}");
        }
    }

    // ------------------------------------------------------------------
    // Arayüz
    // ------------------------------------------------------------------

    pub(crate) fn render_tasks(&self, cx: &mut Context<Self>) -> AnyElement {
        let palette = self.palette;
        let accent = palette.focus_accent;
        let on_accent = palette.on_accent();

        let total = self.data.tasks.len();
        let done = self.data.tasks.iter().filter(|task| task.done).count();
        let active_count = total.saturating_sub(done);

        // --- Üst araç çubuğu: özet + filtre ---
        let filter_bar = div()
            .flex_shrink_0()
            .flex()
            .gap(px(2.0))
            .p(px(3.0))
            .rounded(px(12.0))
            .bg(palette.tab_bar_bg)
            .border_1()
            .border_color(palette.subtle_border)
            .children(TaskFilter::ALL.into_iter().map(|filter| {
                let selected = self.task_filter == filter;
                let count = match filter {
                    TaskFilter::All => total,
                    TaskFilter::Active => active_count,
                    TaskFilter::Done => done,
                };
                div()
                    .id(SharedString::from(format!("task-filter-{}", filter.id())))
                    .px(px(10.0))
                    .py(px(5.0))
                    .rounded(px(9.0))
                    .cursor_pointer()
                    .text_size(px(11.0))
                    .font_weight(if selected {
                        FontWeight::SEMIBOLD
                    } else {
                        FontWeight::MEDIUM
                    })
                    .when(selected, |el| el.bg(accent).text_color(on_accent))
                    .when(!selected, |el| {
                        el.text_color(palette.muted)
                            .hover(move |style| style.bg(palette.hover_bg).text_color(palette.text))
                    })
                    .on_click(cx.listener(move |this, _, _, cx| this.set_task_filter(filter, cx)))
                    .child(format!("{} {}", filter.label(), count))
            }));

        let toolbar = div()
            .w_full()
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(12.0))
            .child(
                div()
                    .min_w(px(0.0))
                    .flex()
                    .flex_col()
                    .gap(px(1.0))
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Görev listesi"),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(palette.muted)
                            .child(format!("{} aktif · {} tamamlandı", active_count, done)),
                    ),
            )
            .child(filter_bar);

        // --- Yeni görev formu ---
        let add_button = div()
            .id("add-task-btn")
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .gap(px(4.0))
            .h(px(42.0))
            .px(px(16.0))
            .rounded(px(12.0))
            .bg(accent)
            .text_color(on_accent)
            .font_weight(FontWeight::BOLD)
            .text_sm()
            .cursor_pointer()
            .hover(|style| style.opacity(0.9))
            .active(|style| style.opacity(0.75))
            .on_click(cx.listener(|this, _, window, cx| {
                let title = this.task_input.read(cx).content().trim().to_string();
                if title.is_empty() {
                    return;
                }
                this.add_task(title);
                this.task_input
                    .update(cx, |input, cx| input.reset(window, cx));
                let handle = this.task_input.read(cx).handle(cx);
                window.focus(&handle, cx);
                cx.notify();
            }))
            .child("+")
            .child("Ekle");

        let add_dec = div()
            .id("add-est-dec")
            .size(px(30.0))
            .rounded(px(10.0))
            .flex()
            .items_center()
            .justify_center()
            .text_sm()
            .bg(palette.control_bg)
            .border_1()
            .border_color(palette.chip_border)
            .text_color(palette.text)
            .when(self.task_estimate > 1, |el| {
                el.cursor_pointer()
                    .hover(move |style| style.bg(palette.control_hover))
            })
            .when(self.task_estimate <= 1, |el| el.opacity(0.4))
            .on_click(cx.listener(|this, _, _, cx| this.adjust_task_estimate(-1, cx)))
            .child("−");

        let add_inc = div()
            .id("add-est-inc")
            .size(px(30.0))
            .rounded(px(10.0))
            .flex()
            .items_center()
            .justify_center()
            .text_sm()
            .bg(palette.control_bg)
            .border_1()
            .border_color(palette.chip_border)
            .text_color(palette.text)
            .when(self.task_estimate < MAX_ESTIMATE, |el| {
                el.cursor_pointer()
                    .hover(move |style| style.bg(palette.control_hover))
            })
            .when(self.task_estimate >= MAX_ESTIMATE, |el| el.opacity(0.4))
            .on_click(cx.listener(|this, _, _, cx| this.adjust_task_estimate(1, cx)))
            .child("+");

        let add_stepper = div()
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(px(4.0))
            .child(add_dec)
            .child(
                div()
                    .min_w(px(78.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_xs()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(accent)
                    .child(format!("{} pomodoro", self.task_estimate)),
            )
            .child(add_inc);

        let add_form = div()
            .w_full()
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(px(8.0))
            .p(px(10.0))
            .rounded(px(16.0))
            .bg(palette.subtle_bg)
            .border_1()
            .border_color(palette.subtle_border)
            .child(div().flex_1().min_w(px(0.0)).child(self.task_input.clone()))
            .child(add_stepper)
            .child(add_button);

        // --- Düzenleme formu (bir görev düzenleniyorsa) ---
        let edit_form: Option<AnyElement> = if self.editing_task.is_some() {
            let edit_dec = div()
                .id("edit-est-dec")
                .size(px(30.0))
                .rounded(px(10.0))
                .flex()
                .items_center()
                .justify_center()
                .text_sm()
                .bg(palette.control_bg)
                .border_1()
                .border_color(palette.chip_border)
                .text_color(palette.text)
                .when(self.edit_estimate > 1, |el| {
                    el.cursor_pointer()
                        .hover(move |style| style.bg(palette.control_hover))
                })
                .when(self.edit_estimate <= 1, |el| el.opacity(0.4))
                .on_click(cx.listener(|this, _, _, cx| this.adjust_edit_estimate(-1, cx)))
                .child("−");

            let edit_inc = div()
                .id("edit-est-inc")
                .size(px(30.0))
                .rounded(px(10.0))
                .flex()
                .items_center()
                .justify_center()
                .text_sm()
                .bg(palette.control_bg)
                .border_1()
                .border_color(palette.chip_border)
                .text_color(palette.text)
                .when(self.edit_estimate < MAX_ESTIMATE, |el| {
                    el.cursor_pointer()
                        .hover(move |style| style.bg(palette.control_hover))
                })
                .when(self.edit_estimate >= MAX_ESTIMATE, |el| el.opacity(0.4))
                .on_click(cx.listener(|this, _, _, cx| this.adjust_edit_estimate(1, cx)))
                .child("+");

            let save_button = div()
                .id("save-task-btn")
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .h(px(42.0))
                .px(px(14.0))
                .rounded(px(12.0))
                .bg(accent)
                .text_color(on_accent)
                .font_weight(FontWeight::BOLD)
                .text_sm()
                .cursor_pointer()
                .hover(|style| style.opacity(0.9))
                .active(|style| style.opacity(0.75))
                .on_click(cx.listener(|this, _, window, cx| {
                    let title = this.edit_input.read(cx).content().trim().to_string();
                    if title.is_empty() {
                        return;
                    }
                    this.save_edit(title);
                    this.edit_input
                        .update(cx, |input, cx| input.reset(window, cx));
                    window.focus(&this.focus_handle, cx);
                    cx.notify();
                }))
                .child("Kaydet");

            let cancel_button = div()
                .id("cancel-edit-btn")
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .h(px(42.0))
                .px(px(14.0))
                .rounded(px(12.0))
                .bg(palette.control_bg)
                .border_1()
                .border_color(palette.chip_border)
                .text_color(palette.text)
                .text_sm()
                .font_weight(FontWeight::MEDIUM)
                .cursor_pointer()
                .hover(move |style| style.bg(palette.control_hover))
                .active(|style| style.opacity(0.75))
                .on_click(cx.listener(|this, _, window, cx| this.cancel_edit(window, cx)))
                .child("İptal");

            let edit_stepper = div()
                .flex_shrink_0()
                .flex()
                .items_center()
                .gap(px(4.0))
                .child(edit_dec)
                .child(
                    div()
                        .min_w(px(78.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_xs()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(accent)
                        .child(format!("{} pomodoro", self.edit_estimate)),
                )
                .child(edit_inc);

            Some(
                div()
                    .w_full()
                    .flex_shrink_0()
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .p(px(10.0))
                    .rounded(px(16.0))
                    .bg(accent.opacity(0.05))
                    .border_1()
                    .border_color(accent.opacity(0.35))
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(div().flex_1().min_w(px(0.0)).child(self.edit_input.clone()))
                            .child(save_button)
                            .child(cancel_button),
                    )
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(palette.muted)
                                    .child("Tahmini pomodoro"),
                            )
                            .child(edit_stepper),
                    )
                    .into_any_element(),
            )
        } else {
            None
        };

        // --- Görev listesi ---
        let tasks = self.visible_tasks();
        let list_empty = tasks.is_empty();
        let empty_message = match self.task_filter {
            TaskFilter::All => "Henüz görev yok. Yukarıdan ilk görevini ekle.",
            TaskFilter::Active => "Aktif görev yok. Yeni bir görev ekleyebilirsin.",
            TaskFilter::Done => "Henüz tamamlanan görev yok.",
        };
        let rows = tasks.into_iter().map(|task| self.render_task_row(task, cx));

        let list = div()
            .id("task-list")
            .w_full()
            .flex_1()
            .min_h(px(0.0))
            .flex()
            .flex_col()
            .gap(px(8.0))
            .overflow_y_scroll()
            .pr(px(4.0))
            .when(list_empty, |el| {
                el.child(
                    div()
                        .w_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .py(px(36.0))
                        .px(px(16.0))
                        .rounded(px(16.0))
                        .border_1()
                        .border_dashed()
                        .border_color(palette.subtle_border)
                        .text_sm()
                        .text_color(palette.muted)
                        .child(empty_message),
                )
            })
            .children(rows);

        div()
            .w_full()
            .flex_1()
            .min_h(px(0.0))
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(toolbar)
            .child(add_form)
            .children(edit_form)
            .child(list)
            .child(
                div()
                    .w_full()
                    .flex_shrink_0()
                    .text_size(px(11.0))
                    .text_color(palette.hint)
                    .child("İpucu: Aktif görev seçiliyken tamamlanan her odak oturumu göreve eklenir. Sıralamak için görevleri sürükleyebilirsin."),
            )
            .into_any_element()
    }

    fn render_task_row(&self, task: TaskItem, cx: &mut Context<Self>) -> AnyElement {
        let palette = self.palette;
        let id = task.id;
        let done = task.done;
        let is_active = self.data.active_task_id == Some(id);
        let drag_payload = TaskDrag {
            id,
            title: task.title.clone(),
        };

        let indicator = div()
            .w(px(3.0))
            .h(px(34.0))
            .flex_shrink_0()
            .rounded_full()
            .bg(if is_active {
                palette.focus_accent
            } else {
                palette.focus_accent.opacity(0.0)
            });

        let checkbox = div()
            .id(SharedString::from(format!("task-check-{id}")))
            .flex()
            .flex_shrink_0()
            .items_center()
            .justify_center()
            .size(px(22.0))
            .rounded(px(7.0))
            .border_1()
            .border_color(if done {
                palette.short_accent
            } else {
                palette.input_border
            })
            .bg(if done {
                palette.short_accent
            } else {
                palette.panel
            })
            .cursor_pointer()
            .when(done, |el| {
                el.child(
                    div()
                        .text_color(palette.on_accent())
                        .text_size(px(13.0))
                        .font_weight(FontWeight::BOLD)
                        .child("✓"),
                )
            })
            .on_click(cx.listener(move |this, _, _, cx| {
                this.toggle_task_done(id);
                cx.notify();
            }));

        let title_block = div()
            .id(SharedString::from(format!("task-title-{id}")))
            .flex_1()
            .min_w(px(0.0))
            .flex()
            .flex_col()
            .gap(px(6.0))
            .cursor_move()
            .on_drag(drag_payload, move |drag: &TaskDrag, position, _, cx| {
                let title = drag.title.clone();
                cx.new(move |_| TaskDragPreview {
                    title,
                    palette,
                    position,
                })
            })
            .child(
                div()
                    .text_sm()
                    .font_weight(FontWeight::MEDIUM)
                    .truncate()
                    .when(done, |el| el.line_through().text_color(palette.muted))
                    .child(task.title.clone()),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        div()
                            .h(px(5.0))
                            .flex_1()
                            .rounded_full()
                            .bg(palette.track)
                            .child(
                                div()
                                    .h(px(5.0))
                                    .rounded_full()
                                    .bg(if done {
                                        palette.short_accent
                                    } else {
                                        palette.focus_accent
                                    })
                                    .w(relative(task.progress_ratio())),
                            ),
                    )
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(if done {
                                palette.short_accent
                            } else {
                                palette.muted
                            })
                            .child(format!("{}/{}", task.completed, task.estimated)),
                    ),
            );

        let active_button = div()
            .id(SharedString::from(format!("task-active-{id}")))
            .px(px(8.0))
            .py(px(4.0))
            .rounded(px(9.0))
            .text_size(px(11.0))
            .when(is_active, |el| {
                el.bg(palette.focus_accent)
                    .text_color(palette.on_accent())
                    .font_weight(FontWeight::SEMIBOLD)
            })
            .when(!is_active, |el| {
                el.bg(palette.control_bg)
                    .border_1()
                    .border_color(palette.chip_border)
                    .text_color(palette.muted)
                    .hover(move |style| style.bg(palette.control_hover).text_color(palette.text))
            })
            .when(done, |el| el.opacity(0.35))
            .on_click(cx.listener(move |this, _, _, cx| {
                if this.data.task(id).is_some_and(|task| task.done) {
                    return;
                }
                this.set_active_task(id);
                cx.notify();
            }))
            .child(if is_active { "Aktif" } else { "Seç" });

        let edit_button = div()
            .id(SharedString::from(format!("task-edit-{id}")))
            .px(px(8.0))
            .py(px(4.0))
            .rounded(px(9.0))
            .text_size(px(11.0))
            .text_color(palette.muted)
            .cursor_pointer()
            .hover(move |style| style.bg(palette.control_hover).text_color(palette.text))
            .on_click(cx.listener(move |this, _, window, cx| this.begin_edit(id, window, cx)))
            .child("Düzenle");

        let delete_button = div()
            .id(SharedString::from(format!("task-delete-{id}")))
            .px(px(8.0))
            .py(px(4.0))
            .rounded(px(9.0))
            .text_size(px(11.0))
            .text_color(palette.muted)
            .cursor_pointer()
            .hover(move |style| style.bg(palette.control_hover).text_color(palette.danger))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.delete_task(id);
                cx.notify();
            }))
            .child("Sil");

        div()
            .id(SharedString::from(format!("task-{id}")))
            .w_full()
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(px(10.0))
            .px(px(10.0))
            .py(px(8.0))
            .rounded(px(16.0))
            .when(is_active, |el| {
                el.bg(palette.focus_accent.opacity(0.08))
                    .border_1()
                    .border_color(palette.focus_accent.opacity(0.45))
            })
            .when(!is_active, |el| {
                el.bg(palette.subtle_bg)
                    .border_1()
                    .border_color(palette.subtle_border)
                    .hover(move |style| style.bg(palette.hover_bg))
            })
            .on_drop(cx.listener(move |this, drag: &TaskDrag, _, cx| {
                this.reorder_task(drag.id, id);
                cx.notify();
            }))
            .child(indicator)
            .child(checkbox)
            .child(title_block)
            .child(
                div()
                    .flex()
                    .flex_shrink_0()
                    .items_center()
                    .gap(px(2.0))
                    .child(active_button)
                    .child(edit_button)
                    .child(delete_button),
            )
            .into_any_element()
    }
}
