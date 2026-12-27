//! İstatistik ekranı: günlük/haftalık özet, son 7 gün grafiği ve görev dağılımı.
//!
//! Hesaplama mantığı (`compute_stats`) GPUI'den bağımsızdır ve birim testleri
//! vardır; `render_stats` yalnızca bu özeti minimalist kartlarla çizer.

use std::collections::HashMap;

use chrono::{Datelike, Duration as ChronoDuration, Local, NaiveDate, TimeZone};
use gpui::{AnyElement, Context, FontWeight, Rgba, div, prelude::*, px, relative};

use crate::Pomodoro;
use crate::models::AppData;

#[derive(Clone, Debug)]
pub struct DayStat {
    pub label: String,
    pub secs: u64,
    pub is_today: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TaskStat {
    pub title: String,
    pub secs: u64,
}

/// Geçmiş listesinde gösterilen tek bir tamamlanmış odak oturumu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionHistoryItem {
    pub started_at: u64,
    pub title: String,
    pub secs: u64,
}

/// Geçmiş bölümünde en fazla kaç oturum listelenir.
pub const HISTORY_LIMIT: usize = 30;

#[derive(Clone, Debug, Default)]
pub struct StatsSummary {
    pub total_secs: u64,
    pub today_secs: u64,
    pub week_secs: u64,
    pub pomodoro_count: usize,
    pub today_pomodoros: usize,
    pub done_tasks: usize,
    pub total_tasks: usize,
    pub days: Vec<DayStat>,
    pub task_stats: Vec<TaskStat>,
    pub history: Vec<SessionHistoryItem>,
}

fn local_date(unix_secs: u64) -> NaiveDate {
    Local
        .timestamp_opt(unix_secs as i64, 0)
        .single()
        .map(|dt| dt.date_naive())
        .unwrap_or_else(|| Local::now().date_naive())
}

/// Tüm oturum geçmişinden istatistik özetini üretir.
pub fn compute_stats(data: &AppData) -> StatsSummary {
    let today = Local::now().date_naive();
    let week_start = today - ChronoDuration::days(today.weekday().num_days_from_monday() as i64);

    let mut total_secs = 0u64;
    let mut today_secs = 0u64;
    let mut week_secs = 0u64;
    let mut pomodoro_count = 0usize;
    let mut today_pomodoros = 0usize;
    let mut per_day: HashMap<NaiveDate, u64> = HashMap::new();
    let mut per_task: HashMap<Option<u64>, u64> = HashMap::new();

    for session in &data.sessions {
        if !session.is_focus() {
            continue;
        }
        total_secs += session.duration_secs;
        pomodoro_count += 1;
        let date = local_date(session.started_at);
        if date == today {
            today_secs += session.duration_secs;
            today_pomodoros += 1;
        }
        if date >= week_start && date <= today {
            week_secs += session.duration_secs;
        }
        *per_day.entry(date).or_default() += session.duration_secs;
        *per_task.entry(session.task_id).or_default() += session.duration_secs;
    }

    // Pazartesi = 0 ... Pazar = 6 (chrono: num_days_from_monday)
    const WEEKDAYS_TR: [&str; 7] = ["Pzt", "Sal", "Çar", "Per", "Cum", "Cmt", "Paz"];
    let days: Vec<DayStat> = (0..7)
        .rev()
        .map(|offset| {
            let date = today - ChronoDuration::days(offset);
            let is_today = offset == 0;
            let secs = per_day.get(&date).copied().unwrap_or(0);
            let label = if is_today {
                "Bugün".to_string()
            } else {
                WEEKDAYS_TR[date.weekday().num_days_from_monday() as usize].to_string()
            };
            DayStat {
                label,
                secs,
                is_today,
            }
        })
        .collect();

    let mut task_stats: Vec<TaskStat> = per_task
        .into_iter()
        .filter(|(_, secs)| *secs > 0)
        .map(|(task_id, secs)| {
            let title = match task_id {
                Some(id) => data
                    .task(id)
                    .map(|task| task.title.clone())
                    .unwrap_or_else(|| "Silinmiş görev".to_string()),
                None => "Görevsiz".to_string(),
            };
            TaskStat { title, secs }
        })
        .collect();
    task_stats.sort_by(|a, b| b.secs.cmp(&a.secs).then_with(|| a.title.cmp(&b.title)));

    let task_title = |task_id: Option<u64>| match task_id {
        Some(id) => data
            .task(id)
            .map(|task| task.title.clone())
            .unwrap_or_else(|| "Silinmiş görev".to_string()),
        None => "Görevsiz".to_string(),
    };

    let mut history: Vec<SessionHistoryItem> = data
        .sessions
        .iter()
        .filter(|session| session.is_focus() && session.completed)
        .map(|session| SessionHistoryItem {
            started_at: session.started_at,
            title: task_title(session.task_id),
            secs: session.duration_secs,
        })
        .collect();
    history.sort_by(|a, b| {
        b.started_at
            .cmp(&a.started_at)
            .then_with(|| b.secs.cmp(&a.secs))
    });
    history.truncate(HISTORY_LIMIT);

    StatsSummary {
        total_secs,
        today_secs,
        week_secs,
        pomodoro_count,
        today_pomodoros,
        done_tasks: data.tasks.iter().filter(|task| task.done).count(),
        total_tasks: data.tasks.len(),
        days,
        task_stats,
        history,
    }
}

/// `started_at` unix zamanını "23.12 14:05" biçiminde yerel saate çevirir.
pub fn format_session_time(unix_secs: u64) -> String {
    Local
        .timestamp_opt(unix_secs as i64, 0)
        .single()
        .map(|dt| dt.format("%d.%m %H:%M").to_string())
        .unwrap_or_else(|| "—".to_string())
}

/// Saniyeyi "12 dk" / "1 sa 25 dk" biçiminde insan okur hale getirir.
pub fn format_duration(secs: u64) -> String {
    let total_minutes = secs / 60;
    let hours = total_minutes / 60;
    let minutes = total_minutes % 60;
    if hours > 0 {
        if minutes > 0 {
            format!("{hours} sa {minutes} dk")
        } else {
            format!("{hours} sa")
        }
    } else {
        format!("{minutes} dk")
    }
}

impl Pomodoro {
    pub(crate) fn render_stats(&self, _cx: &mut Context<Self>) -> AnyElement {
        let palette = self.palette;
        let stats = compute_stats(&self.data);

        let summary_card =
            |label: &'static str, value: String, sub: String, tone: Rgba| -> AnyElement {
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .p(px(14.0))
                    .rounded(px(16.0))
                    .bg(palette.subtle_bg)
                    .border_1()
                    .border_color(palette.subtle_border)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(div().size(px(6.0)).rounded_full().bg(tone))
                            .child(
                                div()
                                    .text_size(px(10.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(palette.muted)
                                    .child(label),
                            ),
                    )
                    .child(
                        div()
                            .text_lg()
                            .font_weight(FontWeight::BOLD)
                            .truncate()
                            .child(value),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(palette.muted)
                            .truncate()
                            .child(sub),
                    )
                    .into_any_element()
            };

        let summary_row = div()
            .w_full()
            .flex_shrink_0()
            .flex()
            .gap(px(10.0))
            .child(summary_card(
                "Toplam odak",
                format_duration(stats.total_secs),
                "tüm zamanlar".to_string(),
                palette.focus_accent,
            ))
            .child(summary_card(
                "Pomodoro",
                stats.pomodoro_count.to_string(),
                format!("bugün {}", format_duration(stats.today_secs)),
                palette.focus_gradient_end,
            ))
            .child(summary_card(
                "Bu hafta",
                format_duration(stats.week_secs),
                "Pazartesi'den beri".to_string(),
                palette.short_accent,
            ))
            .child(summary_card(
                "Görevler",
                format!("{} / {}", stats.done_tasks, stats.total_tasks),
                "tamamlandı".to_string(),
                palette.interval_accent,
            ));

        // --- Son 7 gün bar grafiği ---
        let max_day_secs = stats
            .days
            .iter()
            .map(|day| day.secs)
            .max()
            .unwrap_or(0)
            .max(1);
        let bar_area_height = 78.0_f32;
        let bars = stats.days.iter().map(|day| {
            let ratio = day.secs as f32 / max_day_secs as f32;
            let bar_height = if day.secs == 0 {
                3.0
            } else {
                (ratio * bar_area_height).max(5.0)
            };
            let minutes = (day.secs as f32 / 60.0).round() as u64;
            let value_label = if day.secs == 0 {
                "—".to_string()
            } else {
                format!("{minutes}")
            };
            let bar_color = if day.is_today {
                palette.focus_accent
            } else {
                palette.focus_accent.opacity(0.28)
            };

            div()
                .flex_1()
                .min_w(px(0.0))
                .flex()
                .flex_col()
                .items_center()
                .gap(px(6.0))
                .child(
                    div()
                        .text_size(px(10.0))
                        .when(day.is_today, |el| {
                            el.text_color(palette.focus_accent)
                                .font_weight(FontWeight::SEMIBOLD)
                        })
                        .when(!day.is_today, |el| el.text_color(palette.muted))
                        .child(value_label),
                )
                .child(
                    div()
                        .w_full()
                        .h(px(bar_area_height))
                        .flex()
                        .justify_center()
                        .items_end()
                        .child(
                            div()
                                .w(px(18.0))
                                .h(px(bar_height))
                                .rounded(px(6.0))
                                .bg(bar_color),
                        ),
                )
                .child(
                    div()
                        .text_xs()
                        .when(day.is_today, |el| {
                            el.text_color(palette.focus_accent)
                                .font_weight(FontWeight::SEMIBOLD)
                        })
                        .when(!day.is_today, |el| el.text_color(palette.muted))
                        .child(day.label.clone()),
                )
                .into_any_element()
        });

        let chart_section = div()
            .w_full()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .p(px(14.0))
            .rounded(px(16.0))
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
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Son 7 gün"),
                    )
                    .child(div().text_xs().text_color(palette.muted).child("odak (dk)")),
            )
            .child(div().w_full().flex().gap(px(4.0)).children(bars));

        // --- Görev bazlı süre dağılımı ---
        let task_section_body: AnyElement = if stats.task_stats.is_empty() {
            div()
                .text_xs()
                .text_color(palette.muted)
                .child("Henüz odak oturumu kaydı yok.")
                .into_any_element()
        } else {
            let max_task_secs = stats
                .task_stats
                .first()
                .map(|item| item.secs)
                .unwrap_or(1)
                .max(1);
            let rows = stats.task_stats.iter().map(|item| {
                let ratio = item.secs as f32 / max_task_secs as f32;
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(px(5.0))
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .min_w(px(0.0))
                                    .flex_1()
                                    .text_sm()
                                    .truncate()
                                    .child(item.title.clone()),
                            )
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(palette.muted)
                                    .child(format_duration(item.secs)),
                            ),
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
                                    .bg(palette.long_accent)
                                    .w(relative(ratio)),
                            ),
                    )
                    .into_any_element()
            });
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap(px(10.0))
                .children(rows)
                .into_any_element()
        };

        let task_section = div()
            .w_full()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .p(px(14.0))
            .rounded(px(16.0))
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
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Görev dağılımı"),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(palette.muted)
                            .child(format!("{} görev", stats.task_stats.len())),
                    ),
            )
            .child(task_section_body);

        // --- Son oturumlar (geçmiş) ---
        let history_body: AnyElement = if stats.history.is_empty() {
            div()
                .text_xs()
                .text_color(palette.muted)
                .child("Henüz tamamlanmış oturum yok.")
                .into_any_element()
        } else {
            let rows = stats.history.iter().enumerate().map(|(idx, item)| {
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .py(px(7.0))
                    .when(idx > 0, |el| {
                        el.border_t_1().border_color(palette.subtle_border)
                    })
                    .child(
                        div()
                            .min_w(px(0.0))
                            .flex_1()
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .child(
                                div()
                                    .text_sm()
                                    .truncate()
                                    .when(item.title == "Görevsiz", |el| {
                                        el.text_color(palette.muted).text_size(px(11.0))
                                    })
                                    .child(item.title.clone()),
                            )
                            .child(
                                div()
                                    .text_size(px(10.0))
                                    .text_color(palette.muted)
                                    .child(format_session_time(item.started_at)),
                            ),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(palette.focus_accent)
                            .child(format_duration(item.secs)),
                    )
                    .into_any_element()
            });
            div()
                .w_full()
                .flex()
                .flex_col()
                .children(rows)
                .into_any_element()
        };

        let history_section = div()
            .w(px(224.0))
            .flex_shrink_0()
            .flex()
            .flex_col()
            .gap(px(4.0))
            .p(px(14.0))
            .rounded(px(16.0))
            .bg(palette.subtle_bg)
            .border_1()
            .border_color(palette.subtle_border)
            .child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Son oturumlar"),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(palette.muted)
                            .child(format!("{} kayıt", stats.history.len())),
                    ),
            )
            .child(history_body);

        let left_column = div()
            .flex_1()
            .min_w(px(0.0))
            .flex_shrink_0()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(chart_section)
            .child(task_section);

        let dashboard_row = div()
            .w_full()
            .flex_shrink_0()
            .flex()
            .items_start()
            .gap(px(12.0))
            .child(left_column)
            .child(history_section);

        div()
            .id("stats-scroll")
            .w_full()
            .flex_1()
            .min_h(px(0.0))
            .flex()
            .flex_col()
            .gap(px(12.0))
            .overflow_y_scroll()
            .pr(px(4.0))
            .child(summary_row)
            .child(dashboard_row)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{SessionRecord, TaskItem, now_unix};

    fn focus_session(id: u64, task_id: Option<u64>, started_at: u64, secs: u64) -> SessionRecord {
        SessionRecord {
            id,
            task_id,
            phase: "focus".to_string(),
            started_at,
            duration_secs: secs,
            completed: true,
        }
    }

    #[test]
    fn format_duration_reads_naturally() {
        assert_eq!(format_duration(0), "0 dk");
        assert_eq!(format_duration(59), "0 dk");
        assert_eq!(format_duration(1500), "25 dk");
        assert_eq!(format_duration(3600), "1 sa");
        assert_eq!(format_duration(5400), "1 sa 30 dk");
    }

    #[test]
    fn compute_stats_aggregates_sessions_and_tasks() {
        let now = now_unix();
        let mut data = AppData {
            tasks: vec![
                TaskItem::new(1, "Rapor".into(), 2, now),
                TaskItem::new(2, "Bitti".into(), 1, now),
            ],
            sessions: vec![
                focus_session(1, Some(1), now, 1500),
                focus_session(2, Some(1), now, 1500),
                focus_session(3, None, now, 600),
                // Atlanan (completed=false) oturum sayılmamalı:
                SessionRecord {
                    completed: false,
                    ..focus_session(4, Some(1), now, 9000)
                },
                // Mola oturumu sayılmamalı:
                SessionRecord {
                    phase: "short_break".into(),
                    ..focus_session(5, Some(1), now, 300)
                },
            ],
            next_task_id: 3,
            next_session_id: 6,
            active_task_id: None,
        };
        data.tasks[1].done = true;

        let stats = compute_stats(&data);

        assert_eq!(stats.total_secs, 3600);
        assert_eq!(stats.pomodoro_count, 3);
        assert_eq!(stats.today_pomodoros, 3);
        assert_eq!(stats.today_secs, 3600);
        assert_eq!(stats.done_tasks, 1);
        assert_eq!(stats.total_tasks, 2);
        assert_eq!(stats.days.len(), 7);
        assert!(stats.days.last().unwrap().is_today);
        assert_eq!(stats.days.last().unwrap().secs, 3600);

        assert_eq!(
            stats.task_stats,
            vec![
                TaskStat {
                    title: "Rapor".into(),
                    secs: 3000
                },
                TaskStat {
                    title: "Görevsiz".into(),
                    secs: 600
                },
            ]
        );
    }

    #[test]
    fn deleted_task_sessions_show_placeholder() {
        let now = now_unix();
        let data = AppData {
            sessions: vec![focus_session(1, Some(42), now, 1200)],
            ..Default::default()
        };
        let stats = compute_stats(&data);
        assert_eq!(stats.task_stats.len(), 1);
        assert_eq!(stats.task_stats[0].title, "Silinmiş görev");
        assert_eq!(stats.task_stats[0].secs, 1200);
        assert_eq!(stats.history.len(), 1);
        assert_eq!(stats.history[0].title, "Silinmiş görev");
    }

    #[test]
    fn history_is_newest_first_and_skips_unfinished() {
        let now = now_unix();
        let data = AppData {
            tasks: vec![TaskItem::new(1, "Rapor".into(), 2, now)],
            sessions: vec![
                focus_session(1, Some(1), now - 7200, 1500),
                focus_session(2, None, now - 3600, 1500),
                focus_session(3, Some(1), now, 600),
                SessionRecord {
                    completed: false,
                    ..focus_session(4, Some(1), now, 1500)
                },
            ],
            ..Default::default()
        };
        let stats = compute_stats(&data);
        assert_eq!(stats.history.len(), 3);
        assert_eq!(stats.history[0].secs, 600);
        assert_eq!(stats.history[0].title, "Rapor");
        assert_eq!(stats.history[1].title, "Görevsiz");
        assert_eq!(stats.history[2].secs, 1500);
        assert!(stats.history[0].started_at >= stats.history[1].started_at);
        assert!(stats.history[1].started_at >= stats.history[2].started_at);
    }
}
