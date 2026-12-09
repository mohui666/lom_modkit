//! Browse original instructions without expanding the regular step palette.
use super::*;

pub(super) const TITLE: &str = "native.library.title";

const COMMON: &[&str] = &[
    "block:flash",
    "topmaskgradient.Show",
    "block:shake",
    "block:shock",
    "os_mask.Show",
    "maincamera.FadeVolume",
    "mainui.ShowPicture",
    "cgvideopanel.Open",
];

#[derive(Clone, Copy, Default, Eq, PartialEq)]
enum Group {
    #[default]
    Common,
    Presentation,
    Characters,
    Dialogue,
    Checks,
    Variables,
    Chapters,
    Gameplay,
    Panels,
}

impl Group {
    const ALL: [Self; 9] = [
        Self::Common,
        Self::Presentation,
        Self::Characters,
        Self::Dialogue,
        Self::Checks,
        Self::Variables,
        Self::Chapters,
        Self::Gameplay,
        Self::Panels,
    ];

    fn key(self) -> &'static str {
        match self {
            Self::Common => "native.library.common",
            Self::Presentation => "native.library.presentation",
            Self::Characters => "native.library.characters",
            Self::Dialogue => "native.library.dialogue",
            Self::Checks => "native.library.checks",
            Self::Variables => "native.library.variables",
            Self::Chapters => "native.library.chapters",
            Self::Gameplay => "native.library.gameplay",
            Self::Panels => "native.library.panels",
        }
    }

    fn of(id: &str) -> Self {
        match id {
            "block:shock" | "block:vshock" | "setcharacter" | "intropanel.Show" => Self::Characters,
            "say"
            | "choose"
            | "setsaydialog"
            | "setmenudialog"
            | "luamanager.CloseDialog"
            | "luamanager.GetStoryText" => Self::Dialogue,
            "runblock" | "runwait" | "wait" | "return" => Self::Checks,
            "local" | "getvar" => Self::Variables,
            "luamanager.PlayMusic"
            | "luamanager.PlayEnvSound"
            | "luamanager.PlaySound"
            | "luamanager.FadeOutMusic"
            | "luamanager.FadeOutEnvSound"
            | "luamanager.StopMusic" => Self::Presentation,
            "luamanager.GetStatData"
            | "luamanager.ResetBattleSkill"
            | "luamanager.SetBattleSkillActive"
            | "luamanager.SetPlayerBattleSkill"
            | "luamanager.SetMissionTime" => Self::Gameplay,
            _ if id.starts_with("set:") => Self::Variables,
            _ if id.starts_with("block:") => Self::Presentation,
            _ if id.starts_with("mainui.") && id.ends_with("Picture") => Self::Presentation,
            _ => match id.split('.').next().unwrap_or_default() {
                "anim" | "cgpanel" | "cgvideopanel" | "effects" | "flowcharts" | "maincamera"
                | "movieblack" | "os_mask" | "topmaskgradient" | "transitionblack" => {
                    Self::Presentation
                }
                "characters" | "stage" => Self::Characters,
                "menudialogs" => Self::Dialogue,
                "checkpointmanager" | "dicemenudialog" | "math" => Self::Checks,
                "luamanager" => Self::Chapters,
                "statmodifymanager" => Self::Gameplay,
                _ => Self::Panels,
            },
        }
    }
}

pub(super) fn matching(query: &str) -> Vec<(String, String)> {
    let query = query.trim().to_lowercase();
    let mut matches: Vec<_> = crate::native_forms::presets()
        .filter(|(id, label)| crate::forms::resource_matches(id, label, &query))
        .collect();
    matches.sort_by_key(|(id, label)| {
        let label = label.to_lowercase();
        let ordinary = !COMMON.contains(&id.as_str());
        (
            label != query && !id.eq_ignore_ascii_case(&query),
            !label.starts_with(&query),
            ordinary,
        )
    });
    matches
}

fn browse(group: Group) -> Vec<(String, String)> {
    let presets = crate::native_forms::presets();
    if group == Group::Common {
        let by_id: BTreeMap<_, _> = presets.collect();
        COMMON
            .iter()
            .filter_map(|id| by_id.get(*id).map(|label| (id.to_string(), label.clone())))
            .collect()
    } else {
        presets.filter(|(id, _)| Group::of(id) == group).collect()
    }
}

#[derive(Clone)]
pub(super) struct Library {
    query: String,
    group: Group,
    focus: bool,
    composing: bool,
    cursor: Option<usize>,
}

impl Library {
    pub(super) fn new(query: &str) -> Self {
        Self {
            query: query.trim().to_owned(),
            group: Group::Common,
            focus: true,
            composing: false,
            cursor: None,
        }
    }

    pub(super) fn show(&mut self, ctx: &egui::Context) -> (bool, Option<String>) {
        let search_id = egui::Id::new("native-library-search");
        let search_focused = self.focus || ctx.memory(|memory| memory.has_focus(search_id));
        let (enter, escape, movement) = if search_focused {
            quick_tools::quick_dialog_keys(ctx, &mut self.composing)
        } else {
            (false, false, 0)
        };
        let available = ctx.content_rect().size();
        let size = egui::vec2(
            (available.x - 72.0).clamp(280.0, 650.0),
            (available.y - 72.0).clamp(265.0, 466.0),
        );
        let mut close = escape;
        let mut chosen = None;
        let modal = egui::Modal::new(egui::Id::new("native-library"))
            .frame(shell::dialog_frame_for(ctx))
            .show(ctx, |outer| {
                let (rect, _) = outer.allocate_exact_size(size, egui::Sense::hover());
                let mut panel = outer.new_child(egui::UiBuilder::new().max_rect(rect));
                panel.set_clip_rect(rect);
                let header_rect = egui::Rect::from_min_size(rect.min, egui::vec2(size.x, 36.0));
                let mut header = panel.new_child(egui::UiBuilder::new().max_rect(header_rect));
                close |= shell::dialog_header(&mut header, &crate::i18n::key(TITLE));

                let search_rect = egui::Rect::from_min_size(
                    rect.min + egui::vec2(0.0, 44.0),
                    egui::vec2(size.x, 32.0),
                );
                let search = panel.put(
                    search_rect,
                    egui::TextEdit::singleline(&mut self.query)
                        .id(search_id)
                        .desired_width(search_rect.width())
                        .hint_text(crate::i18n::key("native.library.search")),
                );
                if std::mem::take(&mut self.focus) {
                    search.request_focus();
                }
                if search.changed() {
                    self.cursor = None;
                }

                let top = rect.top() + 90.0;
                let divider = rect.left() + (size.x * 0.24).clamp(96.0, 156.0);
                let groups_rect = egui::Rect::from_min_max(
                    egui::pos2(rect.left(), top),
                    egui::pos2(divider - 10.0, rect.bottom()),
                );
                let list_rect = egui::Rect::from_min_max(egui::pos2(divider + 12.0, top), rect.max);
                panel.painter().vline(
                    divider,
                    top..=rect.bottom(),
                    panel.visuals().widgets.noninteractive.bg_stroke,
                );

                let column = egui::Layout::top_down(egui::Align::Min);
                let mut groups = panel.new_child(
                    egui::UiBuilder::new()
                        .id_salt("groups")
                        .max_rect(groups_rect)
                        .layout(column),
                );
                groups.set_clip_rect(groups_rect);
                egui::ScrollArea::vertical()
                    .id_salt("native-library-groups")
                    .max_height(groups_rect.height())
                    .show(&mut groups, |ui| {
                        let width = ui.available_width();
                        for group in Group::ALL {
                            let active = self.query.trim().is_empty() && self.group == group;
                            if ui
                                .add_sized(
                                    [width, 30.0],
                                    egui::Button::selectable(active, crate::i18n::key(group.key()))
                                        .right_text("")
                                        .truncate(),
                                )
                                .clicked()
                            {
                                self.group = group;
                                self.query.clear();
                                self.cursor = None;
                            }
                        }
                    });

                let searching = !self.query.trim().is_empty();
                let entries = if searching {
                    matching(&self.query)
                } else {
                    browse(self.group)
                };
                if movement != 0 && !entries.is_empty() {
                    self.cursor = Some(
                        self.cursor
                            .map_or(0, |index| index.saturating_add_signed(movement))
                            .min(entries.len() - 1),
                    );
                }
                if enter && (searching || self.cursor.is_some()) {
                    chosen = entries
                        .get(self.cursor.unwrap_or(0))
                        .map(|(id, _)| id.clone());
                }

                let mut list = panel.new_child(
                    egui::UiBuilder::new()
                        .id_salt("list")
                        .max_rect(list_rect)
                        .layout(column),
                );
                list.set_clip_rect(list_rect);
                egui::ScrollArea::vertical()
                    .id_salt((
                        "native-library-entries",
                        self.group.key(),
                        self.query.as_str(),
                    ))
                    .max_height(list_rect.height())
                    .show(&mut list, |ui| {
                        let width = ui.available_width();
                        if entries.is_empty() {
                            ui.label(crate::i18n::key("native.library.empty"));
                        }
                        for (index, (id, label)) in entries.into_iter().enumerate() {
                            let highlighted = self.cursor == Some(index);
                            let row = ui.add_sized(
                                [width, 34.0],
                                egui::Button::selectable(highlighted, label)
                                    .right_text(crate::i18n::key("native.library.insert"))
                                    .truncate(),
                            );
                            if movement != 0 && highlighted {
                                row.scroll_to_me(Some(egui::Align::Center));
                            }
                            if row.on_hover_text(&id).clicked() {
                                chosen = Some(id);
                            }
                        }
                    });
            });
        close |= modal.backdrop_response.clicked() || !search_focused && modal.should_close();
        (close, chosen)
    }
}

impl App {
    pub(super) fn native_library_available(&self) -> bool {
        self.project
            .stories
            .get(&self.current)
            .is_some_and(|story| {
                story.get("vanilla_patch").is_none()
                    && (story.get("vanilla_import").is_none()
                        || story["vanilla_import"]["schema"] == 2)
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn library_keeps_every_preset_browsable_and_searchable() {
        let all: BTreeSet<_> = crate::native_forms::presets().map(|(id, _)| id).collect();
        let groups: Vec<_> = Group::ALL
            .into_iter()
            .skip(1)
            .flat_map(browse)
            .map(|(id, _)| id)
            .collect();
        assert_eq!(groups.len(), all.len());
        assert_eq!(groups.into_iter().collect::<BTreeSet<_>>(), all);
        assert_eq!(browse(Group::Common).len(), COMMON.len());
        assert_eq!(matching("topmaskgradient")[0].0, "topmaskgradient.Show");
        assert_eq!(matching("flash")[0].0, "block:flash");
    }
}
