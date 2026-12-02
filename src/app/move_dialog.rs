//! 「移动到…」：从全库文件夹树里挑一个目标，把选中的文件/文件夹挪过去。
//!
//! 这里只负责挑目标；真正的移动仍走 `service::move_entry`——重名、移进自己
//! 子目录这些规则由服务层把关，失败原因留在弹窗里，不关窗。

use std::collections::HashSet;

use eframe::egui::{self, Align, Align2, CornerRadius, Layout, Stroke, TextEdit, Vec2};

use super::theme;
use super::widgets::{self, Icon};
use super::App;
use crate::service::{EntryView, FolderView};

pub struct MoveDialog {
    pub id: String,
    pub name: String,
    /// 当前所在文件夹：列表里标出来，且不能选（选它等于原地不动）
    pub current_parent: String,
    pub folders: Vec<FolderView>,
    /// 不能当目标的文件夹：自己 + 自己的子孙（文件夹不能移进自己里面）
    pub blocked: HashSet<String>,
    pub target: Option<String>,
    pub filter: String,
    pub error: Option<String>,
}

impl MoveDialog {
    pub fn new(e: &EntryView, folders: Vec<FolderView>) -> Self {
        let mut blocked = HashSet::new();
        if e.kind == "dir" {
            blocked.insert(e.id.clone());
            // 父 id 就在快照里，一路往下收自己的子孙即可，不用再回服务层
            let mut frontier = vec![e.id.clone()];
            while let Some(cur) = frontier.pop() {
                for f in &folders {
                    if f.parent == cur && blocked.insert(f.id.clone()) {
                        frontier.push(f.id.clone());
                    }
                }
            }
        }
        Self {
            id: e.id.clone(),
            name: e.name.clone(),
            current_parent: e.parent.clone(),
            folders,
            blocked,
            target: None,
            filter: String::new(),
            error: None,
        }
    }
}

impl App {
    /// 打开「移动到…」：一次性取文件夹树快照，移动过程中列表不受别的操作影响。
    pub fn open_move_dialog(&mut self, e: &EntryView) {
        if e.deleted_at.is_some() {
            return;
        }
        match crate::service::list_folder_tree(&self.state) {
            Ok(folders) => self.moving = Some(MoveDialog::new(e, folders)),
            Err(err) => self.notify(format!("读取文件夹失败：{err}")),
        }
    }

    /// 确认移动。成功才关弹窗；失败把原因留在里面，方便换个目标再试。
    fn apply_move_dialog(&mut self) {
        let Some(d) = self.moving.take() else { return };
        let Some(target) = d.target.clone() else {
            self.moving = Some(d);
            return;
        };
        let label = d
            .folders
            .iter()
            .find(|f| f.id == target)
            .map(|f| f.path.clone())
            .unwrap_or_else(|| "目标文件夹".into());
        match crate::service::move_entry(&self.state, &d.id, &target) {
            Ok(v) => {
                self.notify(format!("已把「{}」移动到「{label}」", d.name));
                if self.selected.as_ref().is_some_and(|s| s.id == v.id) {
                    self.selected = Some(v);
                }
                self.need_list = true;
                // 位置变了，「在哪里」的提示要重算
                self.invalidate_duplicates();
            }
            Err(e) => {
                let mut d = d;
                d.error = Some(format!("{e}"));
                self.moving = Some(d);
            }
        }
    }

    pub fn show_move_dialog(&mut self, ctx: &egui::Context) {
        if self.moving.is_none() {
            return;
        }
        if !self.unlocked() {
            self.moving = None;
            return;
        }

        let mut close = ctx.input(|i| i.key_pressed(egui::Key::Escape));
        let mut apply = false;

        // 遮罩（与确认弹窗、批量重命名一致）
        egui::Area::new(egui::Id::new("move-dialog-mask"))
            .order(egui::Order::Foreground)
            .fixed_pos(egui::Pos2::ZERO)
            .show(ctx, |ui| {
                let screen = ctx.input(|i| i.raw.screen_rect).unwrap_or(egui::Rect::EVERYTHING);
                ui.painter().rect_filled(
                    screen,
                    0.0,
                    egui::Color32::from_rgba_unmultiplied(27, 27, 25, 56),
                );
            });

        egui::Area::new(egui::Id::new("move-dialog"))
            .order(egui::Order::Foreground)
            .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                let Some(d) = self.moving.as_mut() else { return };
                egui::Frame::new()
                    .fill(theme::PANEL)
                    .corner_radius(CornerRadius::same(12))
                    .stroke(Stroke::new(1.0, theme::LINE))
                    .inner_margin(egui::Margin::same(18))
                    .show(ui, |ui| {
                        ui.set_min_width(460.0);
                        ui.set_max_width(460.0);

                        // ── 标题 ──
                        ui.horizontal(|ui| {
                            ui.label(
                                egui::RichText::new("移动到…")
                                    .text_style(egui::TextStyle::Name("H2".into()))
                                    .color(theme::TEXT),
                            );
                            ui.label(
                                egui::RichText::new(format!("「{}」", d.name))
                                    .size(12.0)
                                    .color(theme::MUTED),
                            );
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if widgets::icon_button(ui, Icon::X, "关闭（Esc）").clicked() {
                                    close = true;
                                }
                            });
                        });
                        ui.label(
                            egui::RichText::new("选一个文件夹作为新位置；目标里已有同名项会自动加 (2)")
                                .size(11.5)
                                .color(theme::FAINT),
                        );

                        ui.add_space(8.0);
                        ui.add(
                            TextEdit::singleline(&mut d.filter)
                                .hint_text("筛选文件夹")
                                .desired_width(f32::INFINITY),
                        );
                        ui.add_space(6.0);

                        // ── 文件夹树 ──
                        egui::ScrollArea::vertical()
                            .max_height(320.0)
                            .auto_shrink([false, true])
                            .show(ui, |ui| {
                                let needle = d.filter.trim().to_lowercase();
                                let mut shown = 0usize;
                                for f in &d.folders {
                                    if !needle.is_empty()
                                        && !f.path.to_lowercase().contains(&needle)
                                    {
                                        continue;
                                    }
                                    shown += 1;
                                    let current = f.id == d.current_parent;
                                    let blocked = d.blocked.contains(&f.id);
                                    let selected = d.target.as_deref() == Some(f.id.as_str());
                                    ui.horizontal(|ui| {
                                        ui.add_space(4.0 + f.depth as f32 * 14.0);
                                        let mut text = egui::RichText::new(&f.name).size(12.5);
                                        text = if current || blocked {
                                            text.color(theme::FAINT)
                                        } else if f.depth == 0 {
                                            text.strong().color(theme::TEXT)
                                        } else {
                                            text.color(theme::TEXT)
                                        };
                                        let resp = ui
                                            .add_enabled_ui(!current && !blocked, |ui| {
                                                ui.selectable_label(selected, text)
                                            })
                                            .inner;
                                        if resp.clicked() {
                                            d.target = Some(f.id.clone());
                                        }
                                        if current {
                                            ui.label(
                                                egui::RichText::new("当前所在")
                                                    .size(10.5)
                                                    .color(theme::FAINT),
                                            );
                                        } else if blocked {
                                            ui.label(
                                                egui::RichText::new("不能移进自己")
                                                    .size(10.5)
                                                    .color(theme::FAINT),
                                            );
                                        }
                                    });
                                }
                                if shown == 0 {
                                    ui.add_space(10.0);
                                    ui.label(
                                        egui::RichText::new("没有匹配的文件夹")
                                            .size(12.0)
                                            .color(theme::FAINT),
                                    );
                                }
                            });

                        if let Some(err) = &d.error {
                            ui.add_space(4.0);
                            ui.label(egui::RichText::new(err).size(12.0).color(theme::DANGER));
                        }

                        ui.add_space(10.0);
                        let chosen = d
                            .target
                            .as_ref()
                            .and_then(|t| d.folders.iter().find(|f| &f.id == t))
                            .map(|f| f.path.clone());
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if widgets::ghost_button(ui, "取消").clicked() {
                                close = true;
                            }
                            let btn = egui::Button::new(
                                egui::RichText::new("移动到这里").color(theme::WHITE),
                            )
                            .fill(theme::ACCENT)
                            .corner_radius(CornerRadius::same(8))
                            .min_size(Vec2::new(0.0, 34.0));
                            if ui.add_enabled(chosen.is_some(), btn).clicked() {
                                apply = true;
                            }
                            if let Some(p) = &chosen {
                                ui.label(egui::RichText::new(p).size(11.0).color(theme::FAINT));
                            }
                        });
                    });
            });

        if close {
            self.moving = None;
        }
        if apply {
            self.apply_move_dialog();
        }
    }
}
