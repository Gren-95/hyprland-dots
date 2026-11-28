//! The rows of the Snapshots section: the head with the list and Create,
//! each snapshot with Delete and Restore, the restore confirmation, Delete
//! all, and the schedule editor.

use iced::widget::text_input;
use iced::{Element, Length};
use lucide_iced::bytes as ico;

use super::{Doing, KEEP, Msg, Restore, State};
use crate::style::Action;
use crate::timeshift::{self, Config, LEVELS};
use crate::ui;

impl State {
    /// The Snapshots section, or None without Timeshift.
    pub fn rows(&self) -> Option<Vec<Element<'_, Msg>>> {
        if !timeshift::installed() {
            return None;
        }
        let mut rows: Vec<Element<'_, Msg>> = Vec::new();
        if let Some(e) = &self.error {
            rows.push(ui::error(e));
        }
        let idle = self.doing.is_none();
        rows.push(self.head(idle));
        if let Some(comment) = &self.comment {
            let field = text_input("Comment (optional)", comment)
                .on_input(Msg::Comment)
                .on_submit(Msg::Create);
            rows.push(
                iced::widget::container(ui::input_group(
                    field,
                    vec![
                        ("Cancel", Some(Msg::CancelCreate), Action::Normal),
                        ("Create", idle.then_some(Msg::Create), Action::Primary),
                    ],
                ))
                .padding([4, 14])
                .into(),
            );
        }
        if let Some(listing) = &self.listing {
            if listing.snapshots.is_empty() {
                rows.push(ui::note("No snapshots"));
            }
            // Newest first.
            for s in listing.snapshots.iter().rev() {
                rows.push(self.snapshot_row(s, idle));
                if let Some(r) = self.restoring.as_ref().filter(|r| r.name == s.name) {
                    rows.extend(self.restore_rows(s, r, idle));
                }
            }
            if !listing.snapshots.is_empty() {
                let label = match self.confirm_all {
                    0 => "Delete all",
                    1 => "Sure?",
                    _ => "Every snapshot, really?",
                };
                let kind = if self.confirm_all == 0 {
                    Action::Normal
                } else {
                    Action::Danger
                };
                rows.push(ui::item(
                    ico::TRASH,
                    "Delete all snapshots".into(),
                    format!("{} snapshots", listing.snapshots.len()),
                    vec![ui::action(label, idle.then_some(Msg::DeleteAll), kind)],
                ));
            }
        }
        rows.extend(self.schedule_rows(idle));
        Some(rows)
    }

    fn head(&self, idle: bool) -> Element<'_, Msg> {
        let detail = if let Some(doing) = &self.doing {
            if self.progress.is_empty() {
                format!("{}…", doing.words())
            } else {
                format!("{}: {}", doing.words(), self.progress)
            }
        } else if let Some(l) = &self.listing {
            let mut d = format!("{} snapshots", l.snapshots.len());
            if !l.free.is_empty() {
                d.push_str(&format!(" · {} free", l.free));
            }
            if !l.device.is_empty() {
                d.push_str(&format!(" on {}", l.device.trim_start_matches("/dev/")));
            }
            d
        } else {
            let mode = match self.config() {
                Some(c) if c.btrfs() => "Btrfs",
                Some(_) => "Rsync",
                None => "Timeshift",
            };
            format!("{mode} · the list needs the administrator password")
        };
        let list = if self.listing.is_some() {
            (ico::REFRESH_CW, "Refresh")
        } else {
            (ico::LIST, "Show them")
        };
        ui::item(
            ico::ARCHIVE,
            "Timeshift snapshots".into(),
            detail,
            vec![
                ui::icon_action(list.0, list.1, idle.then_some(Msg::List), Action::Normal),
                ui::action(
                    "Create…",
                    (idle && self.comment.is_none()).then_some(Msg::StartCreate),
                    Action::Normal,
                ),
            ],
        )
    }

    fn snapshot_row<'a>(&'a self, s: &'a timeshift::Snapshot, idle: bool) -> Element<'a, Msg> {
        let mut detail: Vec<String> = Vec::new();
        if !s.description.is_empty() {
            detail.push(s.description.clone());
        }
        if !s.tags.is_empty() {
            detail.push(s.tag_words());
        }
        let controls = if self.doing == Some(Doing::Delete(s.name.clone())) {
            vec![ui::note("Working…")]
        } else {
            vec![
                ui::confirm_action(
                    ico::TRASH,
                    "Delete",
                    self.confirming.as_ref() == Some(&s.name),
                    idle.then(|| Msg::Delete(s.name.clone())),
                ),
                ui::action(
                    "Restore…",
                    (idle && self.restoring.is_none()).then(|| Msg::StartRestore(s.name.clone())),
                    Action::Normal,
                ),
            ]
        };
        ui::item(ico::HARD_DRIVE, s.when(), detail.join(" · "), controls)
    }

    /// Under a snapshot: what a restore does, the bootloader option in
    /// rsync mode, Cancel and Restore and restart.
    fn restore_rows<'a>(&'a self, s: &timeshift::Snapshot, r: &Restore, idle: bool) -> Vec<Element<'a, Msg>> {
        let btrfs = self.config().is_some_and(Config::btrfs);
        let mut rows = vec![ui::branch(
            ui::item(
                ico::TRIANGLE_EXCLAMATION_POINT,
                format!("Restore {}?", s.when()),
                "The system goes back to this snapshot, then the computer restarts".into(),
                vec![],
            ),
            false,
        )];
        if !btrfs {
            rows.push(ui::branch(
                ui::item(
                    ico::HARD_DRIVE_DOWNLOAD,
                    "Reinstall the bootloader".into(),
                    "Recommended unless the bootloader is fine".into(),
                    vec![ui::switch(r.grub, Some(Msg::Grub))],
                ),
                false,
            ));
        }
        rows.push(ui::branch(
            iced::widget::container(ui::button_group(vec![
                ("Cancel", Some(Msg::CancelRestore), Action::Normal),
                ("Restore and restart", idle.then_some(Msg::Restore), Action::Danger),
            ]))
            .padding([6, 14])
            .into(),
            true,
        ));
        rows
    }

    /// The schedule row, and its editor under it while open.
    fn schedule_rows(&self, idle: bool) -> Vec<Element<'_, Msg>> {
        let summary = match &self.config {
            None => "Loading…".to_string(),
            Some(Err(e)) => e.clone(),
            Some(Ok(c)) => c.schedule_summary(),
        };
        let mut rows = vec![ui::item(
            ico::CALENDAR_CLOCK,
            "Schedule".into(),
            summary,
            vec![ui::disclosure(self.schedule_open, Msg::ToggleSchedule)],
        )];
        let (true, Some(draft)) = (self.schedule_open, self.draft.as_ref()) else {
            return rows;
        };
        for (level, label) in LEVELS {
            let on = draft.scheduled(level);
            let count = draft.count(level).clamp(1, KEEP.len() as u32);
            let mut controls = Vec::new();
            if on {
                let keep = KEEP
                    .iter()
                    .enumerate()
                    .map(|(i, k)| (*k, i as u32 + 1 == count, Some(Msg::Keep(level, i as u32 + 1))))
                    .collect();
                controls.push(ui::select(keep, Length::Fixed(110.0)));
            }
            controls.push(ui::switch(on, Some(move |b| Msg::Level(level, b))));
            rows.push(ui::branch(
                ui::item(ico::CLOCK, label.to_string(), String::new(), controls),
                false,
            ));
        }
        let btrfs = draft.btrfs();
        rows.push(ui::branch(
            ui::item(
                ico::LAYERS,
                "Type".into(),
                "Btrfs snapshots are instant; rsync copies files to any Linux disk".into(),
                vec![ui::segmented(
                    vec![
                        ("Btrfs", btrfs, Some(Msg::Btrfs(true))),
                        ("Rsync", !btrfs, Some(Msg::Btrfs(false))),
                    ],
                    Length::Fixed(200.0),
                )],
            ),
            false,
        ));
        let device = draft.device();
        let choices: Vec<(&str, bool, Option<Msg>)> = self
            .device_labels
            .iter()
            .map(|(uuid, label)| (label.as_str(), uuid == device, Some(Msg::Device(uuid.clone()))))
            .collect();
        let device_control = if choices.is_empty() {
            ui::note("No usable disk")
        } else {
            ui::select(choices, Length::Fixed(320.0))
        };
        rows.push(ui::branch(
            ui::item(ico::HARD_DRIVE, "Disk".into(), String::new(), vec![device_control]),
            false,
        ));
        let changed = self.config() != Some(draft);
        let save = if self.doing == Some(Doing::Save) {
            ui::note("Working…")
        } else {
            ui::button_group(vec![
                ("Cancel", changed.then_some(Msg::CancelSchedule), Action::Normal),
                ("Save", (changed && idle).then_some(Msg::SaveSchedule), Action::Primary),
            ])
        };
        rows.push(ui::branch(iced::widget::container(save).padding([6, 14]).into(), true));
        rows
    }
}
