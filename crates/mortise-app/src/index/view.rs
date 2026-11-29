//! The module index (S3.1): the app, a filter, then "All modules" and one row per module.

use eframe::egui::{
    self, Align2, FontId, Rect, RichText, Role, ScrollArea, Sense, Stroke, StrokeKind, Ui,
    UiBuilder, Vec2, WidgetInfo, pos2, vec2,
};
use mortise_core::{
    ALL_CODE, AppSnapshot, FindingState, IndexRows, Module, ModuleState, RuntimeByModule,
};

use crate::index::strings;
use crate::runtime::view::Brief;
use crate::ui::draw::{self, Icon, StampState};
use crate::ui::theme::{Face, Palette, Type, radius, size, stroke, ty};

/// Above this many modules a row has one line.
const TWO_LINE_LIMIT: usize = 20;

/// The foot of the strip, with the key that opens the index again.
const STRIP_FOOT_H: f32 = 32.0;
/// The space above the first row and below the last.
const LIST_PAD: f32 = 8.0;
/// The room the sentence takes when the filter leaves no module.
const NO_MATCH_H: f32 = 60.0;
/// The gap between the runtime mark and the finding mark of a row: `.row .marks`.
const MARKS_GAP: f32 = 8.0;

/// The row of the index that is selected: the whole app or one module.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Selection {
    All,
    Module(String),
}

/// What the index needs from the app besides the snapshot.
pub struct IndexState<'a> {
    pub selection: &'a mut Selection,
    /// The text of the filter field.
    pub filter: &'a mut String,
    /// True in the frame the filter field should take focus.
    pub focus_filter: bool,
    /// True while the keyboard is in use: the focus ring is drawn.
    pub keyboard: bool,
    /// True in the frame after the selection moved by key: the row is scrolled into view.
    pub reveal: bool,
    /// True when the index is collapsed to its strip of stamps.
    pub collapsed: bool,
    /// The order: problems, then warnings, then the rest by name. False is by name.
    pub problems_first: bool,
    /// Two lines a row, one line, or one line above 20 modules.
    pub rows: IndexRows,
    pub mac: bool,
    /// The runtime status of the chosen environment, when one is connected.
    pub runtime: Option<IndexRuntime<'a>>,
    /// The name the user gave the app, which is the name of its folder until changed.
    pub name: &'a str,
}

/// The line under the versions: what the running app reports, and where.
#[derive(Debug, Clone, Copy)]
pub struct IndexRuntime<'a> {
    pub brief: Brief,
    pub environment: &'a str,
    /// How many seconds ago the app was asked.
    pub checked: Option<u64>,
    /// What the app reports about each module. Empty without components or without
    /// a module component.
    pub modules: &'a RuntimeByModule,
}

/// What a row says at its right end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RowState {
    /// A module that is turned off: no finding state.
    Off,
    /// The state of a module cannot be read, and it has no findings to show instead.
    None,
    Finding(FindingState),
}

/// The finding state of a module, for its row and for the order of the index.
fn row_state(app: &AppSnapshot, module: &Module) -> RowState {
    match module.state {
        ModuleState::Off => RowState::Off,
        _ => RowState::Finding(app.findings.state_of(&module.name)),
    }
}

/// The modules the index shows, in its order: those a filter leaves (its letters
/// are in the name or in the code, in any case), by name or with problems first.
pub fn ordered<'a>(app: &'a AppSnapshot, filter: &str, problems_first: bool) -> Vec<&'a Module> {
    let wanted = filter.trim().to_lowercase();
    let mut modules: Vec<&Module> = app
        .modules
        .iter()
        .filter(|module| {
            wanted.is_empty()
                || module.name.to_lowercase().contains(&wanted)
                || module.code.to_lowercase().contains(&wanted)
        })
        .collect();
    if problems_first {
        // The sort is stable, so the order by name is kept within each group.
        modules.sort_by_key(|module| attention(app, module));
    }
    modules
}

/// 0 for a module with a problem, 1 for one with a warning, 2 for the rest.
fn attention(app: &AppSnapshot, module: &Module) -> u8 {
    match row_state(app, module) {
        RowState::Finding(FindingState::Problems(_)) => 0,
        RowState::Finding(FindingState::Warning) => 1,
        _ => 2,
    }
}

/// The id of the filter field, to give it focus from a key.
fn focus_id() -> egui::Id {
    egui::Id::unique("mortise-index-row-has-focus")
}

/// True when the selected row of the index held focus in the last frame. Asking forgets it.
pub fn take_row_focus(ctx: &egui::Context) -> bool {
    ctx.data_mut(|data| data.remove_temp::<bool>(focus_id()))
        .unwrap_or(false)
}

pub fn filter_id(ui: &Ui) -> egui::Id {
    ui.scope_id().with("index-filter")
}

struct Row<'a> {
    selection: Selection,
    /// The folder of the module, empty for "All modules". Two folders can carry one
    /// module name, and then one code; the folder keeps the id of each row its own.
    folder: &'a std::path::Path,
    code: &'a str,
    name: &'a str,
    meta: String,
    state: RowState,
    /// The runtime mark, left of the finding mark, when the module has a status.
    runtime: Option<RowRuntime>,
}

/// What the running app reports about the module of a row.
struct RowRuntime {
    brief: Brief,
    /// What a screen reader says: `Billing: Down on production`.
    said: String,
    /// `Down on production, checked 8 s ago`
    tooltip: String,
}

/// True when a row of these modules has a runtime mark.
fn any_runtime(modules: &[&Module], runtime: Option<&RuntimeByModule>) -> bool {
    runtime.is_some_and(|runtime| {
        modules
            .iter()
            .any(|module| runtime.of(&module.name).is_some())
    })
}

/// What the index asked for in a frame.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct IndexAsked {
    /// The order of the list was asked to change.
    pub toggle_order: bool,
    /// "New module" in the footer was pressed.
    pub new_module: bool,
}

/// Paints the index into `rect`. The rect includes the 1 px joint at its right edge.
pub fn index(
    ui: &mut Ui,
    pal: &Palette,
    rect: Rect,
    app: &AppSnapshot,
    state: IndexState<'_>,
) -> IndexAsked {
    ui.painter().rect_filled(rect, 0, pal.panel);
    // The joint between index and workspace. The selected row is painted over it.
    draw::vline(
        ui,
        rect.right() - 1.0,
        rect.top()..rect.bottom(),
        pal.line_2,
    );
    let inner = rect.left()..rect.right() - 1.0;
    let IndexState {
        selection,
        filter,
        focus_filter,
        keyboard,
        reveal,
        collapsed,
        problems_first,
        rows,
        mac,
        runtime,
        name,
    } = state;
    let mut toggle_order = false;
    let mut new_module = false;

    let modules = ordered(app, filter, problems_first);
    // "All modules" carries the problems of the whole app.
    let all_state = match (app.findings.problems(), app.findings.warnings()) {
        (0, 0) => FindingState::Good,
        (0, _) => FindingState::Warning,
        (problems, _) => FindingState::Problems(problems),
    };
    let all = Row {
        selection: Selection::All,
        folder: std::path::Path::new(""),
        code: ALL_CODE,
        name: crate::strings::ALL_MODULES,
        meta: strings::files_covered(
            app.files(),
            app.coverage().and_then(|coverage| coverage.percent()),
        ),
        state: RowState::Finding(all_state),
        runtime: None,
    };
    let (head_bottom, foot_top) = if collapsed {
        // The strip: stamps and marks only, and the key that opens the index again.
        let foot_top = rect.bottom() - STRIP_FOOT_H;
        draw::hline(ui, inner.clone(), foot_top, pal.line);
        let keys = format!("{} B", crate::strings::command_key(mac));
        let cap_w = draw::keycap_width(ui, &keys);
        let cap_right = ((inner.start + inner.end) / 2.0 + cap_w / 2.0).round();
        draw::keycap(ui, pal, pos2(cap_right, foot_top + 16.0), &keys);
        (rect.top(), foot_top)
    } else {
        let head_bottom = head(
            ui,
            pal,
            rect,
            app,
            name,
            filter,
            runtime,
            focus_filter,
            keyboard,
        );
        // Foot: how many modules the filter leaves, or the order of the list.
        let foot_top = rect.bottom() - (8.0 + 15.0 + 8.0 + 1.0);
        draw::hline(ui, inner.clone(), foot_top, pal.line);
        let at = pos2(inner.start + 12.0, foot_top + 1.0 + 8.0);
        if filter.trim().is_empty() {
            let order = if problems_first {
                strings::SORTED_PROBLEMS_FIRST
            } else {
                strings::SORTED_BY_NAME
            };
            let text = draw::paint_text(ui, at, Align2::LEFT_TOP, order, ty::SECONDARY, pal.ink_2);
            // The order is a control: S, or a click on it, changes it.
            let response = ui.interact(
                text.expand(5.0),
                ui.scope_id().with("index-order"),
                Sense::click(),
            );
            response.widget_info(|| WidgetInfo::labeled(Role::Button, true, order));
            if response.hovered() {
                draw::paint_text(ui, at, Align2::LEFT_TOP, order, ty::SECONDARY, pal.ink);
            }
            if keyboard && response.has_focus() {
                draw::focus_ring(ui, pal, text.expand(3.0), radius::STAMP);
            }
            toggle_order = response.clicked();
            draw::tooltip_keys(response, pal, strings::CHANGE_THE_ORDER, "S");
        } else {
            let shown = strings::of_modules(modules.len(), app.modules.len());
            draw::label(ui, at, Align2::LEFT_TOP, &shown, ty::SECONDARY, pal.ink_2);
        }
        // "New module" opens the form of module:make; nothing runs (S3.1, S9.4).
        let button = draw::Button {
            label: crate::strings::NEW_MODULE,
            small: true,
            ..Default::default()
        };
        let foot_mid = (foot_top + 1.0 + rect.bottom()) / 2.0;
        let button_at = pos2(
            inner.end - 9.0 - button.width(ui),
            (foot_mid - button.height() / 2.0).round(),
        );
        new_module = button.show(ui, pal, button_at, keyboard).clicked();
        (head_bottom, foot_top)
    };

    // The list reaches the right edge of the index, so that the selected row can cover the joint.
    let list = Rect::from_min_max(pos2(rect.left(), head_bottom), pos2(rect.right(), foot_top));
    let compact = is_compact(app, rows);
    let row_h = row_height(compact);
    let no_match = (!filter.trim().is_empty() && modules.is_empty())
        .then(|| strings::no_module_matches(filter.trim()));
    // With many modules and problems first, those that need attention get a heading.
    let needing = modules
        .iter()
        .filter(|module| attention(app, module) < 2)
        .count();
    let pinned = compact && problems_first && !collapsed && needing > 0;
    // The strip gives every row room for the runtime mark while one row has it.
    let runtime_column = collapsed && any_runtime(&modules, runtime.map(|r| r.modules));

    ui.scope_builder(UiBuilder::new().max_rect(list), |ui| {
        ScrollArea::vertical()
            .id_salt("index")
            .auto_shrink(false)
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing = Vec2::ZERO;
                ui.add_space(LIST_PAD);
                let mut show = |ui: &mut Ui, row: Row<'_>| {
                    let (slot, _) =
                        ui.allocate_exact_size(vec2(ui.available_width(), row_h), Sense::hover());
                    // Rows start 8 px in from the left edge of the index.
                    let row_rect =
                        Rect::from_min_max(pos2(slot.left() + 8.0, slot.top()), slot.max);
                    let selected = *selection == row.selection;
                    let look = RowLook {
                        selected,
                        focused: selected && keyboard,
                        compact,
                        collapsed,
                        runtime_column,
                    };
                    if index_row(ui, pal, row_rect, &row, look) {
                        *selection = row.selection;
                    }
                    if selected && reveal {
                        ui.scroll_to_rect(row_rect.expand2(vec2(0.0, 8.0)), None);
                    }
                };
                show(ui, all);
                if pinned {
                    group_heading(ui, pal, strings::NEEDS_ATTENTION, needing);
                }
                for (i, module) in modules.iter().enumerate() {
                    if pinned && i == needing {
                        ui.add_space(8.0);
                    }
                    show(ui, module_row(app, module, runtime));
                }
                if let Some(text) = &no_match {
                    let width = ui.available_width() - 14.0 - 13.0;
                    let (slot, _) = ui.allocate_exact_size(
                        vec2(ui.available_width(), NO_MATCH_H),
                        Sense::hover(),
                    );
                    if !collapsed {
                        draw::paragraph(
                            ui,
                            pos2(slot.left() + 14.0, slot.top() + 8.0),
                            text,
                            ty::SECONDARY,
                            pal.ink_2,
                            width,
                        );
                    }
                }
                ui.add_space(LIST_PAD);
            });
    });
    IndexAsked {
        toggle_order,
        new_module,
    }
}

/// True when the rows of the index have one line.
fn is_compact(app: &AppSnapshot, rows: IndexRows) -> bool {
    match rows {
        IndexRows::Automatic => app.modules.len() > TWO_LINE_LIMIT,
        IndexRows::TwoLines => false,
        IndexRows::OneLine => true,
    }
}

fn row_height(compact: bool) -> f32 {
    if compact {
        size::INDEX_ROW_COMPACT_H
    } else {
        size::INDEX_ROW_H
    }
}

/// The width of the strip in an index `height` px high. While a row it shows has a
/// runtime mark, the strip is wider by that mark and its gap. When its rows do not
/// fit, the track of the scrollbar is added at its right, so that the scrollbar does
/// not cover the marks.
pub fn strip_width(
    app: &AppSnapshot,
    filter: &str,
    rows: IndexRows,
    height: f32,
    runtime: Option<&RuntimeByModule>,
) -> f32 {
    let shown = ordered(app, filter, false);
    let modules = shown.len();
    let no_match = if !filter.trim().is_empty() && modules == 0 {
        NO_MATCH_H
    } else {
        0.0
    };
    // "All modules", then one row per module.
    let content =
        2.0 * LIST_PAD + (1 + modules) as f32 * row_height(is_compact(app, rows)) + no_match;
    let marks = if any_runtime(&shown, runtime) {
        size::STATE_MARK + MARKS_GAP
    } else {
        0.0
    };
    let track = if content > height - STRIP_FOOT_H {
        size::SCROLLBAR_W
    } else {
        0.0
    };
    size::INDEX_STRIP_W + marks + track
}

/// The row of one module: its code, its name, its files and coverage, its state, and
/// what the running app reports about it.
fn module_row<'a>(
    app: &AppSnapshot,
    module: &'a Module,
    runtime: Option<IndexRuntime<'_>>,
) -> Row<'a> {
    let state = row_state(app, module);
    let runtime = runtime.and_then(|runtime| {
        let brief = Brief::of_status(runtime.modules.of(&module.name)?.status);
        Some(RowRuntime {
            brief,
            said: strings::module_runtime(&module.name, brief.word, runtime.environment),
            tooltip: crate::strings::runtime_tooltip(
                brief.word,
                runtime.environment,
                runtime.checked,
            ),
        })
    });
    let coverage = module.coverage.and_then(|coverage| coverage.percent());
    Row {
        selection: Selection::Module(module.name.clone()),
        folder: &module.dir,
        code: &module.code,
        name: &module.name,
        meta: if state == RowState::Off {
            strings::files_turned_off(module.files)
        } else {
            strings::files_covered(module.files, coverage)
        },
        // Without a state that can be read there is no check mark to give.
        state: if module.state == ModuleState::Unknown
            && state == RowState::Finding(FindingState::Good)
        {
            RowState::None
        } else {
            state
        },
        runtime,
    }
}

/// The heading of a group of rows: its name and how many modules it holds.
fn group_heading(ui: &mut Ui, pal: &Palette, name: &str, count: usize) {
    let (slot, _) = ui.allocate_exact_size(vec2(ui.available_width(), 27.0), Sense::hover());
    let mid = slot.top() + 9.0 + 7.5;
    draw::label(
        ui,
        pos2(slot.left() + 8.0 + 14.0, mid),
        Align2::LEFT_CENTER,
        name,
        ty::LABEL,
        pal.ink_2,
    );
    draw::label(
        ui,
        pos2(slot.right() - 1.0 - 12.0, mid),
        Align2::RIGHT_CENTER,
        &count.to_string(),
        ty::SECONDARY,
        pal.ink_2,
    );
}

/// The head of the index: the app, how many modules are on, the versions, the filter.
/// Returns its bottom edge.
#[expect(clippy::too_many_arguments)]
fn head(
    ui: &mut Ui,
    pal: &Palette,
    rect: Rect,
    app: &AppSnapshot,
    app_name: &str,
    filter: &mut String,
    runtime: Option<IndexRuntime<'_>>,
    focus_filter: bool,
    keyboard: bool,
) -> f32 {
    let left = rect.left() + 12.0;
    let right = rect.right() - 1.0 - 12.0;
    let on_text = if app.layout.uses_file_activator() {
        strings::of_on(app.modules_on(), app.modules.len())
    } else {
        crate::strings::modules(app.modules.len())
    };
    let on = draw::label(
        ui,
        pos2(right, rect.top() + 12.0 + 18.0),
        Align2::RIGHT_BOTTOM,
        &on_text,
        ty::SECONDARY,
        pal.ink_2,
    );
    let name = draw::galley_elided(ui, app_name, ty::APP_NAME, pal.ink, on.left() - 8.0 - left);
    let name = draw::paint_galley(ui, pos2(left, rect.top() + 12.0), Align2::LEFT_TOP, name);
    draw::announce(ui, name, Role::Heading, app_name);
    draw::label(
        ui,
        pos2(left, rect.top() + 12.0 + 20.0 + 1.0),
        Align2::LEFT_TOP,
        &crate::strings::versions(app.laravel.as_ref(), &app.package),
        ty::SECONDARY,
        pal.ink_2,
    );

    // What the running app reports: a stroke mark, its word, and the environment.
    let mut runtime_h = 0.0;
    if let Some(IndexRuntime {
        brief,
        environment,
        checked,
        ..
    }) = runtime
    {
        runtime_h = 20.0;
        let mid = rect.top() + 12.0 + 20.0 + 1.0 + 16.0 + 3.0 + 8.0;
        let color = brief.tone.color(pal);
        let mark = Rect::from_min_size(pos2(left, mid - 6.0), Vec2::splat(size::STATE_MARK));
        draw::runtime_mark(ui, mark, brief.mark, color);
        let word_type = Type {
            size: 11.5,
            ..ty::LABEL
        };
        let at = pos2(mark.right() + 5.0, mid);
        let word = draw::paint_text(ui, at, Align2::LEFT_CENTER, brief.word, word_type, color);
        let on = crate::strings::on_environment(environment);
        let on = draw::galley_elided(
            ui,
            &on,
            ty::SECONDARY,
            pal.ink_2,
            right - word.right() - 6.0,
        );
        let on = draw::paint_galley(ui, pos2(word.right() + 6.0, mid), Align2::LEFT_CENTER, on);
        // One thing to read aloud, and to point at for when it was checked.
        let said = crate::strings::runtime_tooltip(brief.word, environment, None);
        let line = draw::announce(ui, mark.union(word).union(on), Role::Label, &said);
        draw::tooltip(
            line,
            pal,
            &crate::strings::runtime_tooltip(brief.word, environment, checked),
        );
    }

    // The filter field (C3): 26 px high, a search icon, a key hint that says how to
    // get in and, once inside, how to get out.
    let field = Rect::from_min_max(
        pos2(
            left,
            rect.top() + 12.0 + 20.0 + 1.0 + 16.0 + 9.0 + runtime_h,
        ),
        pos2(right, rect.top() + 84.0 + runtime_h),
    );
    let id = filter_id(ui);
    let focused = ui.memory(|memory| memory.has_focus(id));
    let outline = if focused {
        pal.ink
    } else if ui.rect_contains_pointer(field) {
        pal.ink_2
    } else {
        pal.line_2
    };
    draw::outlined(ui, field, radius::CONTROL, pal.surface, outline);
    let glass = Rect::from_min_size(
        pos2(field.left() + 8.0, field.center().y - 6.5),
        Vec2::splat(13.0),
    );
    let has_text = !filter.is_empty();
    draw::icon(
        ui,
        glass,
        Icon::Search,
        if focused || has_text {
            pal.ink
        } else {
            pal.ink_3
        },
    );
    let keys = if focused || has_text {
        crate::strings::KEY_ESC
    } else {
        "/"
    };
    let cap = draw::keycap(ui, pal, pos2(field.right() - 8.0, field.center().y), keys);

    let text_rect = Rect::from_min_max(
        pos2(glass.right() + 7.0, field.top() + 1.0),
        pos2(cap.left() - 6.0, field.bottom() - 1.0),
    );
    let hint = RichText::new(strings::FILTER_MODULES)
        .color(pal.ink_3)
        .font(FontId::new(12.0, Face::Sans400.family()));
    let edit = egui::TextEdit::singleline(filter)
        .id(id)
        .frame(egui::Frame::NONE)
        .margin(egui::Margin::ZERO)
        .font(FontId::new(12.0, Face::Sans400.family()))
        .text_color(pal.ink)
        .desired_width(text_rect.width())
        .align(Align2::LEFT_CENTER)
        .hint_text(hint);
    let response = ui.put(text_rect, edit);
    response.widget_info(|| WidgetInfo::labeled(Role::TextInput, true, strings::FILTER_MODULES));
    if focus_filter {
        response.request_focus();
    }
    if keyboard && focused {
        draw::focus_ring(ui, pal, field, radius::CONTROL);
    }

    let bottom = field.bottom() + 10.0;
    draw::hline(ui, rect.left()..rect.right() - 1.0, bottom - 1.0, pal.line);
    bottom
}

#[derive(Debug, Clone, Copy)]
struct RowLook {
    selected: bool,
    /// The focus ring is drawn around the row.
    focused: bool,
    /// One line: 26 px, no second line.
    compact: bool,
    /// The index is a strip: the stamp and the mark only.
    collapsed: bool,
    /// The strip has room for a runtime mark left of the finding mark.
    runtime_column: bool,
}

/// Paints one row (C7). Returns true when it was clicked.
fn index_row(ui: &Ui, pal: &Palette, rect: Rect, row: &Row<'_>, look: RowLook) -> bool {
    // The interaction comes first so that hover is known before painting. The list
    // is one stop in the Tab order: the selected row holds focus.
    let id = ui.scope_id().with(("index-row", row.folder));
    let response = ui.interact(rect, id, draw::one_stop(look.selected));
    if response.has_focus() {
        // The arrows move through the modules and into the workspace.
        draw::keep_arrows(ui, id, true, true);
        ui.ctx().data_mut(|data| data.insert_temp(focus_id(), true));
    }
    response
        .widget_info(|| WidgetInfo::selected(Role::ListBoxOption, true, look.selected, row.name));

    let behind = if look.selected {
        // Surface fill, a line on three sides, and 1 px over the joint into the workspace.
        ui.painter().rect_filled(rect, 0, pal.surface);
        draw::hline(ui, rect.left()..rect.right(), rect.top(), pal.line_2);
        draw::hline(
            ui,
            rect.left()..rect.right(),
            rect.bottom() - 1.0,
            pal.line_2,
        );
        draw::vline(ui, rect.left(), rect.top()..rect.bottom(), pal.line_2);
        draw::peg(ui, pal, rect);
        pal.surface
    } else if response.hovered() {
        let fill = Rect::from_min_max(rect.min, pos2(rect.right() - 1.0, rect.bottom()));
        ui.painter().rect_filled(fill, 0, pal.well);
        pal.well
    } else {
        pal.panel
    };

    let mid = rect.center().y;
    let off = row.state == RowState::Off;
    let stamp_state = StampState {
        selected: look.selected,
        off,
    };
    let stamp_min = pos2(rect.left() + 15.0, (mid - size::STAMP_H / 2.0).round());
    let stamp = draw::stamp(ui, pal, stamp_min, row.code, stamp_state);

    // The state at the right end: a mark, and a word or a number where there is room.
    let marks_right = if look.runtime_column {
        stamp.right() + 5.0 + size::STATE_MARK + MARKS_GAP + size::STATE_MARK
    } else if look.collapsed {
        stamp.right() + 5.0 + size::STATE_MARK
    } else {
        rect.right() - 1.0 - 12.0
    };
    let (word, color) = match row.state {
        RowState::Off => (crate::strings::OFF.to_owned(), pal.off),
        RowState::Finding(FindingState::Problems(n)) => (n.to_string(), pal.bad),
        RowState::Finding(FindingState::Warning) => (String::new(), pal.warn),
        RowState::Finding(FindingState::Good) => (String::new(), pal.good),
        RowState::None => (String::new(), pal.off),
    };
    let mut mark_right = marks_right;
    if !word.is_empty() && !look.collapsed {
        let text = draw::paint_text(
            ui,
            pos2(marks_right, mid),
            Align2::RIGHT_CENTER,
            &word,
            ty::LABEL,
            color,
        );
        mark_right = text.left() - 5.0;
    }
    let mark = Rect::from_min_size(
        pos2(
            mark_right - size::STATE_MARK,
            (mid - size::STATE_MARK / 2.0).round(),
        ),
        Vec2::splat(size::STATE_MARK),
    );
    match row.state {
        RowState::Off => draw::mark_off(ui, mark, color),
        RowState::Finding(FindingState::Problems(_)) => draw::mark_bad(ui, mark, color, behind),
        RowState::Finding(FindingState::Warning) => draw::mark_warn(ui, mark, color),
        RowState::Finding(FindingState::Good) => draw::mark_good(ui, mark, color),
        RowState::None => {}
    }

    // The runtime mark: a stroke, 8 px left of the finding mark, announced on its own.
    let mut marks_left = mark.left();
    let mut on_runtime = false;
    if let Some(runtime) = &row.runtime {
        let at = Rect::from_min_size(
            pos2(mark.left() - MARKS_GAP - size::STATE_MARK, mark.top()),
            Vec2::splat(size::STATE_MARK),
        );
        draw::runtime_mark(ui, at, runtime.brief.mark, runtime.brief.tone.color(pal));
        let said = draw::announce(ui, at, Role::Label, &runtime.said);
        on_runtime = said.hovered();
        draw::tooltip(said, pal, &runtime.tooltip);
        marks_left = at.left();
    }

    if !look.collapsed {
        let text_left = rect.left() + 15.0 + 36.0 + 9.0;
        let text_w = (marks_left - 9.0 - text_left).max(0.0);
        let name_type = if off {
            ty::ROW_NAME.with_face(Face::Sans500)
        } else {
            ty::ROW_NAME
        };
        let name_color = if off { pal.ink_2 } else { pal.ink };
        let name = draw::galley_elided(ui, row.name, name_type, name_color, text_w);
        if look.compact {
            draw::paint_galley(ui, pos2(text_left, mid), Align2::LEFT_CENTER, name);
        } else {
            // Name over the second line: 17 and 15 px, centred in the row together.
            let top = (mid - 16.0).round();
            draw::paint_galley(ui, pos2(text_left, top), Align2::LEFT_TOP, name);
            let meta = draw::galley_elided(ui, &row.meta, ty::SECONDARY, pal.ink_2, text_w);
            draw::paint_galley(ui, pos2(text_left, top + 17.0), Align2::LEFT_TOP, meta);
        }
    }

    // Focus is on the index when its row holds it, and also when nothing holds it:
    // J, K and the digit keys work from the start.
    let nothing_focused = ui.memory(|memory| memory.focused()).is_none();
    if look.focused && (response.has_focus() || nothing_focused) {
        draw::ring_is_drawn(ui);
        // The ring is 1 px outside the row, so it needs more room than the list's clip
        // gives. It is drawn over the workspace, which is painted after the index.
        // In the strip it stays inside the strip: its right side runs beside the marks,
        // clear of the track of the scrollbar.
        let (ring, clip) = if look.collapsed {
            let ring = Rect::from_min_max(
                rect.min - vec2(1.0, 1.0),
                pos2(marks_right, rect.bottom() + 1.0),
            );
            (ring, ui.clip_rect())
        } else {
            (rect.expand(1.0), ui.clip_rect().expand2(vec2(4.0, 0.0)))
        };
        let layer = egui::LayerId::new(egui::Order::Foreground, focus_id());
        ui.ctx()
            .layer_painter(layer)
            .with_clip_rect(clip)
            .rect_stroke(
                ring,
                1,
                Stroke::new(stroke::FOCUS_RING, pal.ink),
                StrokeKind::Outside,
            );
    }

    let clicked = response.clicked();
    // In the strip the name is the tooltip of the row, unless the runtime mark has its own.
    if look.collapsed && !on_runtime {
        draw::tooltip(response, pal, row.name);
    }
    clicked
}
