//! The Boundary tab (S5.1 to S5.4): which module uses which, the files that make a
//! link, the links that break a rule, and the rules.

use std::collections::BTreeMap;

use eframe::egui::{
    Align2, Color32, Id, Key, Modifiers, Pos2, Rect, Role, ScrollArea, Sense, Shape, Stroke, Ui,
    UiBuilder, Vec2, WidgetInfo, pos2, vec2,
};
use mortise_core::{
    AllowedUse, AppSnapshot, Link, Module, ModuleState, Reference, Rules, RulesSource, TableReads,
    columns,
};

use crate::app::workspace::WorkAction;
use crate::boundary::strings;
use crate::boundary::surface::{self as surface_view, ModuleSurface, Place, SurfaceInputs};
use crate::ui::draw::{self, Button, ButtonKind, StampState};
use crate::ui::theme::{Face, Palette, Type, radius, size, stroke, ty};

/// Above this many modules the graph of the whole app gives way to a table of links.
pub const GRAPH_LIMIT: usize = 12;
/// At most this many neighbours are drawn on one side of a module.
const NEIGHBOUR_LIMIT: usize = 8;

/// What the Boundary tab keeps for one app.
#[derive(Default)]
pub struct BoundaryState {
    /// The second view of one module is shown: its public surface, not its links.
    pub surface_view: bool,
    /// What the public surface view keeps, by module.
    pub surfaces: BTreeMap<String, ModuleSurface>,
    /// The neighbour whose link is shown under the graph of one module.
    pub other: Option<String>,
    /// The row of the file list that is selected.
    pub file: usize,
    /// "Problems only" in the view of the whole app.
    pub problems_only: bool,
    /// The text of the links filter.
    pub filter: String,
    /// The text of the folders field of the second rule, and the folders it was made from.
    folders_text: String,
    folders_from: Option<Vec<String>>,
}

/// Paints the Boundary tab into `body`, which scrolls.
#[expect(clippy::too_many_arguments)]
pub fn boundary(
    ui: &mut Ui,
    pal: &Palette,
    body: Rect,
    app: &AppSnapshot,
    name: &str,
    module: Option<&Module>,
    state: &mut BoundaryState,
    surface: &SurfaceInputs<'_>,
    keyboard: bool,
    mac: bool,
) -> Option<WorkAction> {
    let mut action = None;
    // P switches between the links of a module and its public surface.
    if module.is_some()
        && !ui.ctx().text_edit_focused()
        && ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::P))
    {
        state.surface_view = !state.surface_view;
    }
    let salt = module.map_or("all", |module| module.name.as_str());
    ui.scope_builder(UiBuilder::new().max_rect(body), |ui| {
        ScrollArea::vertical()
            .id_salt(("boundary", salt))
            .auto_shrink(false)
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing = Vec2::ZERO;
                let origin = ui.cursor().min;
                let width = ui.available_width();
                let view = View {
                    pal,
                    app,
                    name,
                    keyboard,
                    left: origin.x + 16.0,
                    width: width - 32.0,
                };
                let mut y = origin.y + 14.0;
                if let RulesSource::Invalid(message) = &app.rules_source {
                    y = view.note(ui, y, &strings::rules_invalid(message)) + 12.0;
                }
                if let Some(message) = &app.coverage_ignored {
                    y = view.note(ui, y, &strings::coverage_ignored(message)) + 12.0;
                }
                if !app.unknown_rules.is_empty() {
                    let text =
                        strings::unknown_rules(env!("CARGO_PKG_VERSION"), &app.unknown_rules);
                    y = view.note(ui, y, &text) + 12.0;
                }
                // One module has two views: its links and its public surface.
                if let Some(module) = module {
                    let scanned = state
                        .surfaces
                        .get(&module.name)
                        .filter(|_| state.surface_view)
                        .and_then(ModuleSurface::scanned);
                    y = view.views(ui, y, &mut state.surface_view, scanned) + 12.0;
                }
                let bottom = match module {
                    Some(module) if state.surface_view => {
                        let place = Place {
                            pal,
                            area: Rect::from_min_max(pos2(origin.x, y), origin + body.size()),
                            left: view.left,
                            width: view.width,
                            keyboard,
                            mac,
                        };
                        let of_module = state.surfaces.entry(module.name.clone()).or_default();
                        let (bottom, asked) =
                            surface_view::surface(ui, &place, app, module, of_module, surface);
                        if asked.is_some() {
                            action = asked;
                        }
                        bottom
                    }
                    Some(module) => {
                        // A read of tables is no link: each one of the module is a note above.
                        y = view.table_notes(ui, y, Some(&module.name));
                        view.one_module(ui, y, module, state, &mut action)
                    }
                    None if app.modules.len() > GRAPH_LIMIT => {
                        view.links_table(ui, y, state, &mut action)
                    }
                    None => view.all_modules(ui, y, state, &mut action),
                };
                // Tell the scroll area how high the content is.
                ui.allocate_rect(
                    Rect::from_min_max(origin, pos2(origin.x + width, bottom + 16.0)),
                    Sense::hover(),
                );
            });
    });
    action
}

struct View<'a> {
    pal: &'a Palette,
    app: &'a AppSnapshot,
    /// The display name of the app.
    name: &'a str,
    keyboard: bool,
    /// The left edge of the content and its width, inside the 16 px padding.
    left: f32,
    width: f32,
}

/// The name of a module in a graph node.
const NODE_NAME: Type = Type {
    size: 12.0,
    line: 16.0,
    ..ty::BODY.with_face(Face::Sans600)
};

/// A node of a graph: where it is and which module it stands for.
struct Node<'a> {
    rect: Rect,
    module: &'a Module,
}

impl View<'_> {
    fn code(&self, name: &str) -> &str {
        self.app
            .module(name)
            .map_or("", |module| module.code.as_str())
    }

    fn is_off(&self, name: &str) -> bool {
        self.app
            .module(name)
            .is_some_and(|module| module.state == ModuleState::Off)
    }

    fn paragraph(&self, ui: &Ui, y: f32, text: &str) -> f32 {
        draw::paragraph(
            ui,
            pos2(self.left, y),
            text,
            ty::BODY,
            self.pal.ink_2,
            self.width.min(560.0),
        )
        .bottom()
    }

    /// A note for each module that reads tables of another, of `module` alone when it is
    /// given. Returns where the next box goes.
    fn table_notes(&self, ui: &Ui, mut y: f32, module: Option<&str>) -> f32 {
        let of_module = |reads: &&TableReads| {
            module.is_none_or(|module| reads.from == module || reads.to == module)
        };
        for reads in self.app.table_reads.iter().filter(of_module) {
            let text = strings::reads_tables_note(&reads.from, &reads.to, &reads.tables());
            y = self.note(ui, y, &text) + 12.0;
        }
        y
    }

    /// A note (C19): panel fill, line-2 outline, no mark. Returns its bottom edge.
    fn note(&self, ui: &Ui, y: f32, text: &str) -> f32 {
        let galley = draw::galley_wrapped(ui, text, ty::BODY, self.pal.ink, self.width - 24.0);
        let rect =
            Rect::from_min_size(pos2(self.left, y), vec2(self.width, galley.size().y + 18.0));
        draw::outlined(ui, rect, radius::CONTROL, self.pal.panel, self.pal.line_2);
        let text_rect =
            draw::paint_galley(ui, rect.min + vec2(12.0, 9.0), Align2::LEFT_TOP, galley);
        draw::announce(ui, text_rect, Role::Label, text);
        rect.bottom()
    }

    /// The control that switches between the two views of a module, with the key
    /// that does the same. Returns its bottom edge.
    fn views(&self, ui: &Ui, y: f32, surface_view: &mut bool, scanned: Option<u64>) -> f32 {
        let pal = self.pal;
        let labels = [strings::LINKS, crate::strings::PUBLIC_SURFACE];
        let selected = usize::from(*surface_view);
        let (track, clicked) = draw::segmented(
            ui,
            pal,
            pos2(self.left, y),
            strings::VIEW,
            &labels,
            selected,
            self.keyboard,
        );
        if let Some(clicked) = clicked {
            *surface_view = clicked == 1;
        }
        let mid = track.center().y;
        let hint = draw::label(
            ui,
            pos2(track.right() + 10.0, mid),
            Align2::LEFT_CENTER,
            strings::SWITCH_WITH,
            ty::SECONDARY,
            pal.ink_2,
        );
        let cap_w = draw::keycap_width(ui, "P");
        draw::keycap(ui, pal, pos2(hint.right() + 4.0 + cap_w, mid), "P");
        if let Some(seconds) = scanned {
            draw::label(
                ui,
                pos2(self.left + self.width, mid),
                Align2::RIGHT_CENTER,
                &strings::scanned_ago(seconds),
                ty::SECONDARY,
                pal.ink_2,
            );
        }
        track.bottom()
    }

    // --- One module (S5.1, S5.2) ---

    fn one_module(
        &self,
        ui: &mut Ui,
        y: f32,
        module: &Module,
        state: &mut BoundaryState,
        action: &mut Option<WorkAction>,
    ) -> f32 {
        let pal = self.pal;
        let rules = &self.app.rules;
        // Links that break a rule first, so that the "more" node never hides one.
        // Then the most references, then by name.
        let by_weight = |links: &mut Vec<&Link>, name: fn(&Link) -> &str| {
            links.sort_by(|a, b| {
                b.is_problem(rules)
                    .cmp(&a.is_problem(rules))
                    .then_with(|| b.refs.len().cmp(&a.refs.len()))
                    .then_with(|| name(a).cmp(name(b)))
            });
        };
        let mut uses: Vec<&Link> = self.app.uses(&module.name).collect();
        by_weight(&mut uses, |link| &link.to);
        let mut used_by: Vec<&Link> = self.app.used_by(&module.name).collect();
        by_weight(&mut used_by, |link| &link.from);
        if uses.is_empty() && used_by.is_empty() {
            return self.paragraph(ui, y, &strings::no_links_of(&module.name));
        }

        // The neighbour whose link is shown: the one chosen, else the first that breaks a rule.
        let neighbours: Vec<&str> = uses
            .iter()
            .map(|link| link.to.as_str())
            .chain(used_by.iter().map(|link| link.from.as_str()))
            .collect();
        let chosen = state
            .other
            .as_deref()
            .filter(|other| neighbours.contains(other));
        let other = chosen
            .or_else(|| {
                uses.iter()
                    .find(|link| link.is_problem(rules))
                    .map(|link| link.to.as_str())
            })
            .or_else(|| {
                used_by
                    .iter()
                    .find(|link| link.is_problem(rules))
                    .map(|link| link.from.as_str())
            })
            .unwrap_or(neighbours[0])
            .to_owned();

        // The graph: what uses the module on the left, what it uses on the right.
        let rows = uses.len().max(used_by.len()).clamp(1, NEIGHBOUR_LIMIT) as f32;
        let (node_h, gap) = (40.0, 18.0);
        let inner_h = rows * node_h + (rows - 1.0) * gap;
        let graph = Rect::from_min_size(
            pos2(self.left, y),
            vec2(self.width, 16.0 + 20.0 + 14.0 + inner_h + 26.0),
        );
        draw::outlined(ui, graph, radius::CONTROL, Color32::TRANSPARENT, pal.line_2);

        let side_w = ((self.width - 64.0 - 180.0 - 160.0) / 2.0).clamp(130.0, 200.0);
        let left_x = graph.left() + 32.0;
        let right_x = graph.right() - 32.0 - side_w;
        let centre = Rect::from_center_size(
            pos2(
                ((left_x + side_w + right_x) / 2.0).round(),
                (graph.top() + 50.0 + inner_h / 2.0).round(),
            ),
            vec2(180.0, node_h),
        );
        let caption = |ui: &Ui, x: f32, text: &str| {
            draw::label(
                ui,
                pos2(x, graph.top() + 16.0),
                Align2::LEFT_TOP,
                text,
                ty::LABEL,
                pal.ink_2,
            );
        };
        caption(ui, left_x, &strings::used_by_count(used_by.len()));
        caption(ui, centre.left(), strings::SELECTED);
        caption(ui, right_x, &strings::uses_count(uses.len()));

        let column = |count: usize, x: f32| -> Vec<Rect> {
            let shown = count.min(NEIGHBOUR_LIMIT) as f32;
            let height = shown * node_h + (shown - 1.0).max(0.0) * gap;
            let top = graph.top() + 50.0 + ((inner_h - height) / 2.0).round();
            (0..count.min(NEIGHBOUR_LIMIT))
                .map(|i| {
                    Rect::from_min_size(
                        pos2(x, top + i as f32 * (node_h + gap)),
                        vec2(side_w, node_h),
                    )
                })
                .collect()
        };
        let left_slots = column(used_by.len(), left_x);
        let right_slots = column(uses.len(), right_x);

        // One box is lit with its link: the box with keyboard focus, else the box under
        // the pointer. It is known before the connectors are painted, so that they can
        // show it. A module can be on both sides, so the side is part of the id.
        let neighbour_id = |name: &str, left: bool| ui.scope_id().with(("neighbour", name, left));
        let find = |hit: &dyn Fn(Rect, Id) -> bool| {
            let side = |slots: &[Rect], links: &[&Link], name: fn(&Link) -> &str, left: bool| {
                slots.iter().enumerate().position(|(i, slot)| {
                    // The node that stands for the rest is not a module.
                    let more = links.len() > slots.len() && i + 1 == slots.len();
                    !more && hit(*slot, neighbour_id(name(links[i]), left))
                })
            };
            side(&left_slots, &used_by, |link| &link.from, true)
                .map(|i| (true, i))
                .or_else(|| side(&right_slots, &uses, |link| &link.to, false).map(|i| (false, i)))
        };
        let focus = find(&|_, id| self.keyboard && ui.memory(|memory| memory.has_focus(id)));
        let lit = focus.or_else(|| find(&|slot, _| ui.rect_contains_pointer(slot)));
        let light = |at: (bool, usize)| match lit {
            None => Light::Plain,
            Some(lit) if lit == at => Light::Lit,
            Some(_) => Light::Dim,
        };

        // Connectors first, so that the nodes are painted over their ends. Connectors of
        // one side share their bend, so the lit one is painted over the others, and the
        // problem marks over every line.
        let port = |i: usize, count: usize| {
            centre.top() + (i as f32 + 1.0) * node_h / (count as f32 + 1.0)
        };
        let mut lines = Vec::new();
        for (i, slot) in left_slots.iter().enumerate() {
            let problem = left_slots.len() == used_by.len() || i + 1 < left_slots.len();
            let problem = problem && used_by[i].is_problem(rules);
            let to = pos2(centre.left(), port(i, left_slots.len()).round());
            let from = pos2(slot.right(), slot.center().y);
            lines.push((from, to, problem, light((true, i))));
        }
        for (i, slot) in right_slots.iter().enumerate() {
            let problem = right_slots.len() == uses.len() || i + 1 < right_slots.len();
            let problem = problem && uses[i].is_problem(rules);
            let from = pos2(centre.right(), port(i, right_slots.len()).round());
            let to = pos2(slot.left(), slot.center().y);
            lines.push((from, to, problem, light((false, i))));
        }
        lines.sort_by_key(|&(.., light)| light == Light::Lit);
        let marks: Vec<Pos2> = lines
            .into_iter()
            .filter_map(|(from, to, problem, light)| connector(ui, pal, from, to, problem, light))
            .collect();
        for at in marks {
            problem_mark(ui, pal, at);
        }

        // The module itself, in the middle.
        ui.painter().rect(
            centre,
            0,
            pal.panel,
            Stroke::new(1.5, pal.ink),
            eframe::egui::StrokeKind::Inside,
        );
        self.node_text(
            ui,
            centre,
            module,
            &crate::strings::files(module.files),
            pal.ink_2,
            false,
        );

        let mut neighbour =
            |ui: &Ui, slots: &[Rect], links: &[&Link], name: fn(&Link) -> &str, left: bool| {
                for (i, slot) in slots.iter().enumerate() {
                    // When a side has more than fits, the last node stands for the rest.
                    if links.len() > slots.len() && i + 1 == slots.len() {
                        draw::outlined(ui, *slot, 0, pal.surface, pal.line_2);
                        let more = strings::more(links.len() - (slots.len() - 1));
                        draw::label(
                            ui,
                            slot.center(),
                            Align2::CENTER_CENTER,
                            &more,
                            ty::BODY,
                            pal.ink_2,
                        );
                        continue;
                    }
                    let link = links[i];
                    let Some(neighbour) = self.app.module(name(link)) else {
                        continue;
                    };
                    let selected = neighbour.name == other;
                    let response =
                        ui.interact(*slot, neighbour_id(name(link), left), Sense::click());
                    response.widget_info(|| {
                        WidgetInfo::selected(Role::ListBoxOption, true, selected, &neighbour.name)
                    });
                    if response.clicked() {
                        state.other = Some(neighbour.name.clone());
                        state.file = 0;
                    }
                    if selected {
                        ui.painter().rect(
                            *slot,
                            0,
                            pal.well,
                            Stroke::new(1.5, pal.ink),
                            eframe::egui::StrokeKind::Inside,
                        );
                        draw::peg(ui, pal, *slot);
                    } else {
                        let fill = if lit == Some((left, i)) {
                            pal.well
                        } else {
                            pal.surface
                        };
                        draw::outlined(ui, *slot, 0, fill, pal.line_2);
                    }
                    let problem = link.is_problem(rules);
                    let color = if problem { pal.bad } else { pal.ink_2 };
                    let state_text = crate::strings::refs_state(link, rules);
                    self.node_text(ui, *slot, neighbour, &state_text, color, selected);
                    ui.ctx().accesskit_node_builder(response.id, |node| {
                        node.set_description(state_text.as_str());
                    });
                    // The box shortens the text; the tooltip gives the link in the words
                    // of the head of its files, which name every rule it breaks. It shows
                    // for the lit box only, and is made only then.
                    let focused = focus == Some((left, i));
                    if focused || (focus.is_none() && response.hovered()) {
                        let tip = self.neighbour_tip(link);
                        if focused {
                            draw::tooltip_open(&response, pal, &tip);
                        } else {
                            draw::tooltip(response, pal, &tip);
                        }
                    }
                }
            };
        neighbour(ui, &left_slots, &used_by, |link| &link.from, true);
        neighbour(ui, &right_slots, &uses, |link| &link.to, false);

        // Under the graph: the files that make the link with the chosen neighbour.
        let out = self.app.link(&module.name, &other);
        let back = self.app.link(&other, &module.name);
        self.link_files(
            ui,
            graph.bottom() + 12.0,
            &module.name,
            &other,
            out,
            back,
            state,
            action,
        )
    }

    /// The stamp, the name and a second line of a node. The second line may be empty.
    fn node_text(
        &self,
        ui: &Ui,
        rect: Rect,
        module: &Module,
        second: &str,
        color: Color32,
        selected: bool,
    ) {
        let pal = self.pal;
        let mid = rect.center().y;
        let x = rect.left() + if selected { 14.0 } else { 8.0 };
        let off = module.state == ModuleState::Off;
        let stamp = draw::stamp(
            ui,
            pal,
            pos2(x, (mid - size::STAMP_H / 2.0).round()),
            &module.code,
            StampState { selected, off },
        );
        let text_x = stamp.right() + 8.0;
        let text_w = (rect.right() - 8.0 - text_x).max(0.0);
        // The stamp always, the name only when all of it fits: a cut name reads as
        // another module (docs/deviations.md, S31). The full name is the accessible
        // name of the node.
        let name = draw::galley_elided(ui, &module.name, NODE_NAME, pal.ink, text_w);
        let name = (!name.elided).then_some(name);
        let second_type = Type {
            size: 11.0,
            line: 14.0,
            ..ty::CODE
        };
        let second = (!second.is_empty())
            .then(|| draw::galley_elided(ui, second, second_type, color, text_w));
        match (name, second) {
            (Some(name), Some(second)) => {
                draw::paint_galley(ui, pos2(text_x, mid - 15.0), Align2::LEFT_TOP, name);
                draw::paint_galley(ui, pos2(text_x, mid + 1.0), Align2::LEFT_TOP, second);
            }
            (Some(one), None) | (None, Some(one)) => {
                draw::paint_galley(ui, pos2(text_x, mid), Align2::LEFT_CENTER, one);
            }
            (None, None) => {}
        }
    }

    /// The tooltip of a neighbour in the graph: the link, its files and every rule it
    /// breaks. A circle comes first, as in the head of its files, then the other rules.
    fn neighbour_tip(&self, link: &Link) -> String {
        let (note, bad) = self.link_note(&[link]);
        let note = match (link.circular && self.app.rules.no_circular_use, bad) {
            (true, true) => format!("{}. {note}", strings::circular_files(link.files())),
            (true, false) => strings::circular_files(link.files()),
            (false, _) => note,
        };
        strings::neighbour_tip(&crate::strings::a_uses_b(&link.from, &link.to), &note)
    }

    /// The note of the head of the files of a link, or of both directions, outside a
    /// circle: the count of files and every rule they break, the list first. True when
    /// a rule breaks.
    fn link_note(&self, sections: &[&Link]) -> (String, bool) {
        let rules = &self.app.rules;
        let internal: usize = sections.iter().map(|link| link.internal_files()).sum();
        let files: usize = sections.iter().map(|link| link.files()).sum();
        let outside: usize = sections
            .iter()
            .filter(|link| link.outside_allowed)
            .map(|link| link.files())
            .sum();
        if outside > 0 && rules.public_surface_only && internal > 0 {
            // Each count names its files when they may lie in the other direction.
            let within: usize = sections
                .iter()
                .filter(|link| link.outside_allowed)
                .map(|link| link.internal_files())
                .sum();
            let note = if within == internal {
                strings::outside_list_and_internals(outside, internal)
            } else {
                strings::outside_list_and_files_read_internals(outside, internal)
            };
            (note, true)
        } else if outside > 0 {
            (strings::outside_list_files(outside), true)
        } else if rules.public_surface_only && internal > 0 {
            (strings::files_read_internals(internal, files), true)
        } else {
            (crate::strings::files(files as u64), false)
        }
    }

    /// The files of a link, or of both directions when two modules use each other.
    #[expect(clippy::too_many_arguments)]
    fn link_files(
        &self,
        ui: &mut Ui,
        y: f32,
        module: &str,
        other: &str,
        out: Option<&Link>,
        back: Option<&Link>,
        state: &mut BoundaryState,
        action: &mut Option<WorkAction>,
    ) -> f32 {
        let pal = self.pal;
        let rules = &self.app.rules;
        // One section for a link one way, two when the modules use each other.
        // Two modules that use each other are always in one circle.
        let sections: Vec<&Link> = out.into_iter().chain(back).collect();
        let Some(&first_link) = sections.first() else {
            return y;
        };
        // A link one way is part of a circle too when the circle runs through other modules.
        // With the rule "No circular use" off, no circle is reported: the link is shown
        // as any other, under the rule that is on.
        let circle = self
            .app
            .cycles
            .iter()
            .find(|cycle| cycle.modules.iter().any(|member| member == module))
            .filter(|_| first_link.circular && rules.no_circular_use);
        let rows: usize = sections.iter().map(|link| link.refs.len()).sum();
        let titled = sections.len() > 1;
        let section_head = if titled { 30.0 } else { 0.0 };
        // The rule of the public surface, for the modules of the link.
        let surface_rule = || {
            if titled {
                let accepted = [module, other]
                    .iter()
                    .any(|name| self.app.module(name).is_some_and(|m| m.surface.is_some()));
                strings::rule_of_links(module, other, accepted, rules)
            } else {
                let accepted = self
                    .app
                    .module(&first_link.to)
                    .is_some_and(|to| to.surface.is_some());
                strings::rule_of_link(&first_link.to, accepted, rules)
            }
        };
        let reads_internals = sections.iter().any(|link| link.internal_files() > 0);
        // A link outside the list of its module: the rule of that list, then the rule of
        // the public surface when a file breaks that one too.
        let outside = sections.iter().find(|link| link.outside_allowed);
        let footer_text = match (circle, outside) {
            (Some(cycle), _) if cycle.modules.len() > 2 => {
                strings::reported_on_in_circle(&cycle.carrier)
            }
            (Some(cycle), _) => strings::reported_on(&cycle.carrier),
            (None, Some(link)) if rules.public_surface_only && reads_internals => format!(
                "{} {}",
                strings::rule_of_allowed_use(&link.from, rules),
                surface_rule()
            ),
            (None, Some(link)) => strings::rule_of_allowed_use(&link.from, rules),
            (None, None) => surface_rule(),
        };
        let copy = Button {
            label: strings::COPY_PATH,
            ..Default::default()
        };
        let open = Button {
            label: crate::strings::OPEN_IN_EDITOR,
            said: Some(strings::OPEN_FILE_IN_EDITOR),
            kind: ButtonKind::Primary,
            ..Default::default()
        };
        let footer_w = self.width - 26.0 - copy.width(ui) - 8.0 - open.width(ui) - 16.0;
        let footer = draw::galley_wrapped(ui, &footer_text, ty::SECONDARY, pal.ink_2, footer_w);
        let footer_h = (footer.size().y + 20.0).max(46.0);

        // Head: what the link is, and how much of it breaks a rule.
        let (title, note, bad) = match (circle, sections.as_slice()) {
            (Some(cycle), [out, back]) => {
                // The same sentence from either side: the module that carries the finding first.
                let (first, second) = if cycle.carrier == other {
                    (other, module)
                } else {
                    (module, other)
                };
                (
                    crate::strings::use_each_other(first, second),
                    strings::circular_files(out.files() + back.files()),
                    rules.no_circular_use,
                )
            }
            (Some(_), _) => (
                crate::strings::a_uses_b(&first_link.from, &first_link.to),
                strings::circular_files(first_link.files()),
                rules.no_circular_use,
            ),
            (None, _) => {
                let title = if titled {
                    crate::strings::use_each_other(module, other)
                } else {
                    crate::strings::a_uses_b(&first_link.from, &first_link.to)
                };
                let (note, bad) = self.link_note(&sections);
                (title, note, bad)
            }
        };
        let height =
            35.0 + if bad {
                draw::box_head_bad_extra(ui, self.width, &title, &note)
            } else {
                draw::box_head_extra(ui, self.width, &title, &note)
            } + sections.len() as f32 * (section_head + size::TABLE_HEAD_H)
                + rows as f32 * size::TABLE_ROW_H
                + footer_h;
        let panel = Rect::from_min_size(pos2(self.left, y), vec2(self.width, height));
        let mut row_y = if bad {
            draw::box_head_bad(ui, pal, panel, &title, &note)
        } else {
            draw::box_head(ui, pal, panel, &title, &note)
        } - 6.0;

        // The table: a mark, the file, the line, the class it reads. A file that breaks
        // both rules has two marks, so the file column moves right to make room.
        let two_marks = sections.iter().any(|link| {
            !(link.circular && rules.no_circular_use)
                && link.outside_allowed
                && link.refs.iter().any(|reference| reference.internal)
        });
        let file_x = panel.left() + if two_marks { 58.0 } else { 42.0 };
        let reads_x = (panel.left() + panel.width() * 0.63).round();
        let line_right = reads_x - 12.0;
        let mut index = 0;
        let mut selected_path = None;
        // The files are one stop: J and K move through them, Enter opens the file.
        let nav = draw::ListNav::over(ui, ("files", module, other), rows, &mut state.file);
        let mut opened = false;
        for link in &sections {
            if titled {
                let mid = row_y + section_head / 2.0;
                ui.painter().rect_filled(
                    Rect::from_min_max(
                        pos2(panel.left() + 1.0, row_y),
                        pos2(panel.right() - 1.0, row_y + section_head),
                    ),
                    0,
                    pal.panel,
                );
                draw::label(
                    ui,
                    pos2(panel.left() + 13.0, mid),
                    Align2::LEFT_CENTER,
                    &crate::strings::a_uses_b(&link.from, &link.to),
                    ty::BODY.with_face(Face::Sans600),
                    pal.ink,
                );
                draw::label(
                    ui,
                    pos2(panel.right() - 13.0, mid),
                    Align2::RIGHT_CENTER,
                    &crate::strings::files(link.files() as u64),
                    ty::SECONDARY,
                    pal.ink_2,
                );
                row_y += section_head;
            }
            let head_mid = row_y + size::TABLE_HEAD_H / 2.0;
            draw::paint_text(
                ui,
                pos2(file_x, head_mid),
                Align2::LEFT_CENTER,
                strings::COL_FILE,
                ty::LABEL,
                pal.ink_2,
            );
            draw::paint_text(
                ui,
                pos2(line_right, head_mid),
                Align2::RIGHT_CENTER,
                strings::COL_LINE,
                ty::LABEL,
                pal.ink_2,
            );
            draw::paint_text(
                ui,
                pos2(reads_x, head_mid),
                Align2::LEFT_CENTER,
                strings::COL_READS,
                ty::LABEL,
                pal.ink_2,
            );
            row_y += size::TABLE_HEAD_H;
            draw::hline(
                ui,
                panel.left() + 1.0..panel.right() - 1.0,
                row_y - 1.0,
                pal.line_2,
            );

            for reference in &link.refs {
                let row = Rect::from_min_max(
                    pos2(panel.left() + 1.0, row_y),
                    pos2(panel.right() - 1.0, row_y + size::TABLE_ROW_H),
                );
                let selected = index == state.file.min(rows - 1);
                let response = ui.interact(row, nav.id(index), nav.sense(index));
                nav.after(ui, index, &response);
                // Enter on the selected file opens it at the line in the editor.
                if response.clicked() && selected && ui.input(|input| input.key_pressed(Key::Enter))
                {
                    opened = true;
                }
                if response.clicked() {
                    state.file = index;
                }
                let columns = (file_x, line_right, reads_x);
                self.file_row(ui, row, &response, reference, link, selected, columns);
                if selected {
                    selected_path = Some((reference.file.clone(), reference.line));
                }
                index += 1;
                row_y += size::TABLE_ROW_H;
            }
        }

        // Footer: the rule, and what can be done with the selected file.
        let foot = Rect::from_min_max(
            pos2(panel.left() + 1.0, row_y),
            pos2(panel.right() - 1.0, panel.bottom() - 1.0),
        );
        ui.painter().rect_filled(foot, 0, pal.panel);
        draw::hline(ui, foot.left()..foot.right(), foot.top(), pal.line);
        let text = draw::paint_galley(
            ui,
            pos2(foot.left() + 12.0, foot.center().y),
            Align2::LEFT_CENTER,
            footer,
        );
        draw::announce(ui, text, Role::Label, &footer_text);
        let copy_min = pos2(
            foot.right() - 12.0 - copy.width(ui),
            foot.center().y - copy.height() / 2.0,
        );
        let open_min = pos2(copy_min.x - 8.0 - open.width(ui), copy_min.y);
        if (open.show(ui, pal, open_min, self.keyboard).clicked() || opened)
            && let Some((file, line)) = &selected_path
        {
            // The file at the line that names the class.
            *action = Some(WorkAction::OpenInEditor {
                path: self.app.root.join(file),
                line: *line,
            });
        }
        if copy.show(ui, pal, copy_min, self.keyboard).clicked()
            && let Some((path, _)) = selected_path
        {
            *action = Some(WorkAction::CopyPath(path));
        }
        panel.bottom()
    }

    /// The rules one file of a link breaks, outside the list first. A circle is not one of them.
    fn broken_rules(&self, reference: &Reference, link: &Link) -> Vec<&'static str> {
        let mut broken = Vec::new();
        if link.outside_allowed {
            broken.push(strings::ROW_OUTSIDE_LIST);
        }
        if reference.internal {
            broken.push(strings::ROW_READS_INTERNALS);
        }
        broken
    }

    /// Paints one file of a link.
    #[expect(clippy::too_many_arguments)]
    fn file_row(
        &self,
        ui: &Ui,
        row: Rect,
        response: &eframe::egui::Response,
        reference: &Reference,
        link: &Link,
        selected: bool,
        (file_x, line_right, reads_x): (f32, f32, f32),
    ) {
        let pal = self.pal;
        response.widget_info(|| WidgetInfo::selected(Role::Row, true, selected, &reference.file));
        let broken = self.broken_rules(reference, link);
        if !broken.is_empty() {
            // The marks look the same: the description and the tooltip name the rules.
            let said = broken.join(" ");
            ui.ctx()
                .accesskit_node_builder(response.id, |node| node.set_description(said.as_str()));
            response.clone().on_hover_text(said);
        }
        if selected {
            // A selected list row: well fill, a line above and below, and the peg.
            ui.painter().rect_filled(row, 0, pal.well);
            draw::hline(ui, row.left()..row.right(), row.top() - 1.0, pal.line_2);
            draw::hline(ui, row.left()..row.right(), row.bottom() - 1.0, pal.line_2);
            draw::peg(ui, pal, row);
        } else {
            if response.hovered() {
                ui.painter().rect_filled(row, 0, pal.well);
            }
            draw::hline(ui, row.left()..row.right(), row.bottom() - 1.0, pal.line);
        }

        let mid = row.center().y;
        let behind = if selected || response.hovered() {
            pal.well
        } else {
            pal.surface
        };
        let mark = |n: usize| {
            Rect::from_min_size(
                pos2(row.left() + 18.0 + n as f32 * 16.0, mid - 6.0),
                Vec2::splat(size::STATE_MARK),
            )
        };
        // Every file in a circle is marked once: removing either direction ends it.
        // Otherwise a file has one mark per rule it breaks.
        if link.circular && self.app.rules.no_circular_use {
            draw::mark_bad(ui, mark(0), pal.bad, behind);
        } else if broken.is_empty() {
            draw::mark_good(ui, mark(0), pal.good);
        } else {
            for n in 0..broken.len() {
                draw::mark_bad(ui, mark(n), pal.bad, behind);
            }
        }
        let mono = Type {
            size: 11.5,
            ..ty::CODE
        };
        let file = draw::galley_elided(
            ui,
            &reference.file,
            mono,
            pal.ink,
            line_right - 44.0 - file_x,
        );
        draw::paint_galley(ui, pos2(file_x, mid), Align2::LEFT_CENTER, file);
        draw::paint_text(
            ui,
            pos2(line_right, mid),
            Align2::RIGHT_CENTER,
            &reference.line.to_string(),
            mono,
            pal.ink,
        );
        let reads = draw::galley_elided(
            ui,
            &reference.class,
            mono,
            pal.ink,
            row.right() - 12.0 - reads_x,
        );
        draw::paint_galley(ui, pos2(reads_x, mid), Align2::LEFT_CENTER, reads);
    }

    // --- All modules (S5.3) ---

    fn all_modules(
        &self,
        ui: &mut Ui,
        y: f32,
        state: &mut BoundaryState,
        action: &mut Option<WorkAction>,
    ) -> f32 {
        if self.app.modules.is_empty() {
            return self.paragraph(ui, y, &crate::strings::no_modules(self.app, self.name));
        }
        let two = self.width >= 720.0;
        let graph_w = if two {
            ((self.width - 14.0) * 0.6).floor()
        } else {
            self.width
        };
        let graph_bottom = self.app_graph(ui, pos2(self.left, y), graph_w, state, action);

        let side = if two {
            pos2(self.left + graph_w + 14.0, y)
        } else {
            pos2(self.left, graph_bottom + 12.0)
        };
        let side_w = if two {
            self.width - graph_w - 14.0
        } else {
            self.width
        };
        let broken_bottom = self.broken_links(ui, side, side_w, action);
        let rules_bottom = self.rules_box(
            ui,
            pos2(side.x, broken_bottom + 12.0),
            side_w,
            state,
            action,
        );
        graph_bottom.max(rules_bottom)
    }

    /// The graph of the whole app: modules in columns, a module left of what it uses.
    fn app_graph(
        &self,
        ui: &mut Ui,
        min: Pos2,
        width: f32,
        state: &mut BoundaryState,
        action: &mut Option<WorkAction>,
    ) -> f32 {
        let pal = self.pal;
        let rules = &self.app.rules;
        let names: Vec<&str> = self
            .app
            .modules
            .iter()
            .map(|module| module.name.as_str())
            .collect();
        let layout = columns(&names, &self.app.links);
        let tallest = layout.iter().map(Vec::len).max().unwrap_or(1) as f32;
        // A node is never narrower than its stamp. When the columns need more room than
        // the graph has, the nodes and links scroll sideways (docs/deviations.md, S31).
        let cols = layout.len() as f32;
        let (node_w, node_h, row_gap) = (
            ((width - 44.0) / cols - 24.0).clamp(size::STAMP_W + 16.0, 132.0),
            30.0,
            46.0,
        );
        let inner_w = width.max(44.0 + cols * (node_w + 24.0) - 24.0);
        let area_h = tallest * node_h + (tallest - 1.0) * row_gap;
        let rect = Rect::from_min_size(min, vec2(width, 52.0 + area_h + 20.0 + 44.0));
        draw::outlined(ui, rect, radius::CONTROL, Color32::TRANSPARENT, pal.line_2);

        // Head: how many links, and whether all of them are drawn.
        let title = strings::links_between(self.app.links.len(), self.app.modules.len());
        let title_type = ty::BODY.with_face(Face::Sans700);
        let title_rect = draw::paint_text(
            ui,
            pos2(rect.left() + 13.0, rect.top() + 23.0),
            Align2::LEFT_CENTER,
            &title,
            title_type,
            pal.ink,
        );
        draw::announce(ui, title_rect, Role::Heading, &title);
        let labels = [strings::ALL_LINKS, strings::PROBLEMS_ONLY];
        let selected = usize::from(state.problems_only);
        let control_w = 3.0
            + 3.0
            + 2.0
            + labels
                .iter()
                .map(|label| {
                    (draw::galley(
                        ui,
                        label,
                        Type {
                            size: 12.0,
                            line: 12.0,
                            ..ty::CONTROL
                        },
                        Color32::PLACEHOLDER,
                    )
                    .size()
                    .x + 20.0)
                        .ceil()
                })
                .sum::<f32>();
        let control = pos2(rect.right() - 13.0 - control_w, rect.top() + 10.0);
        if let (_, Some(clicked)) =
            draw::segmented(ui, pal, control, "links", &labels, selected, self.keyboard)
        {
            state.problems_only = clicked == 1;
        }

        // Place the nodes, `dx` to the right of where they are without scrolling.
        let area_top = rect.top() + 52.0;
        let step = (inner_w - 44.0 - node_w) / (cols - 1.0).max(1.0);
        let mut body = |ui: &Ui, dx: f32| {
            let mut nodes: Vec<Node<'_>> = Vec::new();
            let mut focused = None;
            for (c, column) in layout.iter().enumerate() {
                let height = column.len() as f32 * node_h + (column.len() as f32 - 1.0) * row_gap;
                let top = area_top + ((area_h - height) / 2.0).round();
                for (r, name) in column.iter().enumerate() {
                    let Some(module) = self.app.module(name) else {
                        continue;
                    };
                    let node_min = pos2(
                        (rect.left() + 22.0 + c as f32 * step + dx).round(),
                        top + r as f32 * (node_h + row_gap),
                    );
                    nodes.push(Node {
                        rect: Rect::from_min_size(node_min, vec2(node_w, node_h)),
                        module,
                    });
                }
            }
            let place = |name: &str| {
                nodes
                    .iter()
                    .find(|node| node.module.name == name)
                    .map(|node| node.rect)
            };

            // Links: lines of straight pieces, with an arrow at the module that is used.
            for link in &self.app.links {
                let problem = link.is_problem(rules);
                if state.problems_only && !problem {
                    continue;
                }
                let (Some(from), Some(to)) = (place(&link.from), place(&link.to)) else {
                    continue;
                };
                if (from.left() - to.left()).abs() < 1.0 {
                    // Two modules of a circle, in one column: one line down, one line up.
                    let down = from.top() < to.top();
                    let x = from.center().x + if down { 22.0 } else { -22.0 };
                    let (start, end) = if down {
                        (from.bottom(), to.top())
                    } else {
                        (from.top(), to.bottom())
                    };
                    straight(ui, pal, pos2(x, start), pos2(x, end), problem);
                } else {
                    // The line runs level from the module that uses, and turns in the gap
                    // before the column of the module that is used. Lines to one module
                    // from different rows turn at slightly different places.
                    let lane = ((from.center().y - area_top) / (node_h + row_gap)).round() * 6.0;
                    let bend = to.left() - 16.0 - lane.clamp(0.0, 30.0);
                    let mark = connector_at(
                        ui,
                        pal,
                        pos2(from.right(), from.center().y),
                        pos2(to.left(), to.center().y),
                        bend,
                        problem,
                        Light::Plain,
                    );
                    if let Some(at) = mark {
                        problem_mark(ui, pal, at);
                    }
                }
            }

            for node in &nodes {
                let response = ui.interact(
                    node.rect,
                    ui.scope_id().with(("graph-node", &node.module.name)),
                    Sense::click(),
                );
                response.widget_info(|| WidgetInfo::labeled(Role::Button, true, &node.module.name));
                // A node that Tab reaches is scrolled into view.
                if response.gained_focus() {
                    response.scroll_to_me(None);
                    focused = Some(node.rect);
                }
                let fill = if response.hovered() {
                    pal.well
                } else {
                    pal.surface
                };
                draw::outlined(ui, node.rect, 0, fill, pal.line_2);
                // The tooltip gives the full name.
                self.node_text(ui, node.rect, node.module, "", pal.ink_2, false);
                if response.clicked() {
                    *action = Some(WorkAction::Select(node.module.name.clone()));
                }
                draw::tooltip(response, pal, &node.module.name);
            }
            focused
        };
        if inner_w > width {
            let band = Rect::from_min_max(
                pos2(rect.left() + 1.0, area_top - 8.0),
                pos2(rect.right() - 1.0, area_top + area_h + 20.0),
            );
            let focused = ui.scope_builder(UiBuilder::new().max_rect(band), |ui| {
                ScrollArea::horizontal()
                    .id_salt("app-graph")
                    .auto_shrink(false)
                    .show(ui, |ui| {
                        let origin = ui.cursor().min;
                        let focused = body(ui, origin.x - band.left());
                        ui.allocate_space(vec2(inner_w - 2.0, band.height()));
                        focused
                    })
                    .inner
            });
            // The graph's scroll area takes the request of both axes: ask the page too.
            if let Some(node) = focused.inner {
                ui.scroll_to_rect(node, None);
            }
        } else {
            body(ui, 0.0);
        }

        let caption_type = Type {
            size: 11.0,
            line: 14.0,
            ..ty::CODE
        };
        let caption = draw::galley_wrapped(
            ui,
            strings::GRAPH_CAPTION,
            caption_type,
            pal.ink_2,
            width - 44.0,
        );
        let caption_rect = draw::paint_galley(
            ui,
            pos2(rect.left() + 22.0, rect.bottom() - 12.0),
            Align2::LEFT_BOTTOM,
            caption,
        );
        draw::announce(ui, caption_rect, Role::Label, strings::GRAPH_CAPTION);
        rect.bottom()
    }

    /// The links that break a rule: a circle once, each link that reads internals, each
    /// link outside the list of its module, and each module that reads tables of another.
    fn broken(&self) -> Vec<(String, usize, String, String)> {
        let rules = &self.app.rules;
        let mut rows = Vec::new();
        if rules.no_circular_use {
            for cycle in &self.app.cycles {
                let files = cycle.files.iter().map(|(_, files)| files).sum();
                let other = self
                    .app
                    .circle_neighbour(&cycle.carrier)
                    .unwrap_or_default()
                    .to_owned();
                let text = match cycle.modules.as_slice() {
                    [a, b] => crate::strings::use_each_other(a, b),
                    modules => crate::strings::use_each_other_in_a_circle(modules),
                };
                rows.push((text, files, cycle.carrier.clone(), other));
            }
        }
        if rules.public_surface_only {
            for link in self
                .app
                .links
                .iter()
                .filter(|link| link.internal_files() > 0)
            {
                let text = strings::reads_internals(&link.from, &link.to);
                rows.push((
                    text,
                    link.internal_files(),
                    link.from.clone(),
                    link.to.clone(),
                ));
            }
        }
        for link in self.app.links.iter().filter(|link| link.outside_allowed) {
            let text = strings::outside_list(&link.from, &link.to);
            rows.push((text, link.files(), link.from.clone(), link.to.clone()));
        }
        // The reads are there only while the rule is on.
        for reads in &self.app.table_reads {
            let text = strings::reads_tables(&reads.from, &reads.to);
            rows.push((text, reads.files(), reads.from.clone(), reads.to.clone()));
        }
        rows
    }

    fn broken_links(&self, ui: &Ui, min: Pos2, width: f32, action: &mut Option<WorkAction>) -> f32 {
        let pal = self.pal;
        let rows = self.broken();
        const ROW: f32 = 30.0;
        let rect = Rect::from_min_size(min, vec2(width, 35.0 + rows.len().max(1) as f32 * ROW));
        let mut y = draw::box_head(ui, pal, rect, strings::LINKS_THAT_BREAK, "") - 6.0;
        let mid = rect.top() + 18.0;
        if rows.is_empty() {
            draw::label(
                ui,
                pos2(rect.right() - 13.0, mid),
                Align2::RIGHT_CENTER,
                crate::strings::GOOD,
                ty::LABEL,
                pal.good,
            );
            // Not in the spec: an app whose links break no rule.
            draw::label(
                ui,
                pos2(rect.left() + 14.0, y + ROW / 2.0),
                Align2::LEFT_CENTER,
                strings::NO_LINK_BREAKS_A_RULE,
                ty::BODY,
                pal.ink_2,
            );
            return rect.bottom();
        }
        let count = crate::strings::problems(rows.len());
        let text = draw::label(
            ui,
            pos2(rect.right() - 13.0, mid),
            Align2::RIGHT_CENTER,
            &count,
            ty::LABEL,
            pal.bad,
        );
        let mark = Rect::from_min_size(
            pos2(text.left() - 5.0 - 12.0, mid - 6.0),
            Vec2::splat(size::STATE_MARK),
        );
        draw::mark_bad(ui, mark, pal.bad, pal.surface);

        let nav = draw::ListNav::new(ui, "broken-links", rows.len());
        for (i, (text, files, module, other)) in rows.iter().enumerate() {
            let row = Rect::from_min_max(
                pos2(rect.left() + 1.0, y),
                pos2(rect.right() - 1.0, y + ROW),
            );
            let response = ui.interact(row, nav.id(i), nav.sense(i));
            nav.after(ui, i, &response);
            response.widget_info(|| WidgetInfo::labeled(Role::Row, true, text));
            if response.hovered() {
                ui.painter()
                    .rect_filled(row.shrink2(vec2(0.0, 0.5)), 0, pal.well);
            }
            if response.clicked() {
                *action = Some(WorkAction::ShowLink {
                    module: module.clone(),
                    other: other.clone(),
                });
            }
            let files_text = crate::strings::files(*files as u64);
            let files_type = Type {
                size: 11.5,
                ..ty::CODE
            };
            let files_rect = draw::paint_text(
                ui,
                pos2(row.right() - 10.0, row.center().y),
                Align2::RIGHT_CENTER,
                &files_text,
                files_type,
                pal.ink_2,
            );
            let text = draw::galley_elided(
                ui,
                text,
                ty::BODY,
                pal.ink,
                files_rect.left() - 12.0 - (row.left() + 13.0),
            );
            draw::paint_galley(
                ui,
                pos2(row.left() + 13.0, row.center().y),
                Align2::LEFT_CENTER,
                text,
            );
            if i + 1 < rows.len() {
                draw::hline(ui, row.left()..row.right(), row.bottom() - 1.0, pal.line);
            }
            y += ROW;
        }
        rect.bottom()
    }

    /// The four rules of the app, and whether `mortise check` fails CI when one breaks.
    fn rules_box(
        &self,
        ui: &mut Ui,
        min: Pos2,
        width: f32,
        state: &mut BoundaryState,
        action: &mut Option<WorkAction>,
    ) -> f32 {
        let pal = self.pal;
        let rules = &self.app.rules;
        // The folders field shows the folders of the rules until it is edited.
        if state.folders_from.as_ref() != Some(&rules.public_folders) {
            state.folders_text = rules.public_folders.join(", ");
            state.folders_from = Some(rules.public_folders.clone());
        }

        let indent = size::CHECKBOX + 8.0;
        let hint_w = width - 26.0 - indent;
        // The labels of the rules wrap at the right edge of the box, as the hints do.
        let label_w = hint_w;
        let labels: f32 = [
            crate::strings::RULE_NO_CIRCULAR,
            crate::strings::RULE_PUBLIC_SURFACE,
            crate::strings::RULE_ALLOWED_USE,
            crate::strings::RULE_OWN_TABLES,
            strings::RULE_FAIL_CI,
        ]
        .iter()
        .map(|label| draw::checkbox_extra(ui, label_w, label))
        .sum();
        let with_surface = self
            .app
            .modules
            .iter()
            .filter(|module| module.surface.is_some())
            .count();
        let accepted = strings::accepted_for(with_surface, self.app.modules.len());
        let hint = draw::galley_wrapped(ui, &accepted, ty::SECONDARY, pal.ink_2, hint_w);
        // The third rule: its switch and how many modules have a list. The lists are
        // written in the file.
        let allowed_on = rules
            .allowed_use
            .as_ref()
            .is_some_and(|allowed| allowed.enabled);
        let with_list = rules.allowed_use.as_ref().map_or(0, |allowed| {
            self.app
                .modules
                .iter()
                .filter(|module| allowed.modules.contains_key(&module.name))
                .count()
        });
        let lists = if with_list == 0 {
            strings::NO_LIST_YET.to_owned()
        } else {
            strings::lists_for(with_list, self.app.modules.len())
        };
        let lists_hint = draw::galley_wrapped(ui, &lists, ty::SECONDARY, pal.ink_2, hint_w);
        // Under the last switch: what `mortise check` without flags gives in this folder.
        let check = &self.app.check_findings;
        let exit = check.check_exit(rules.fail_ci, false);
        let exits = strings::check_exits(exit, check.problems(), check.warnings());
        let exits_hint = draw::galley_wrapped(ui, &exits, ty::SECONDARY, pal.ink_2, hint_w);
        let copy = Button {
            label: crate::strings::COPY_COMMAND,
            small: true,
            ..Default::default()
        };
        let title = strings::rules_for(self.name);
        let height = 41.0
            + draw::box_head_extra(ui, width, &title, strings::RULES_KEPT)
            + labels
            + 24.0
            + 4.0
            + 24.0
            + hint.size().y
            + 6.0
            + size::FIELD_H
            + 8.0
            + 24.0
            + lists_hint.size().y
            + 8.0
            + 24.0
            + 8.0
            + 24.0
            + exits_hint.size().y
            + 6.0
            + copy.height()
            + 12.0;
        let rect = Rect::from_min_size(min, vec2(width, height));
        let mut y = draw::box_head(ui, pal, rect, &title, strings::RULES_KEPT);
        let x = rect.left() + 13.0;

        let rule = |ui: &Ui, y: f32, label: &str, checked: bool, disabled: bool| {
            draw::checkbox_in(
                ui,
                pal,
                pos2(x, y),
                label_w,
                label,
                checked,
                disabled,
                self.keyboard,
            )
        };
        let row = rule(
            ui,
            y,
            crate::strings::RULE_NO_CIRCULAR,
            rules.no_circular_use,
            false,
        );
        if row.clicked() {
            *action = Some(WorkAction::SetRules {
                shown: rules.clone(),
                rules: Rules {
                    no_circular_use: !rules.no_circular_use,
                    ..rules.clone()
                },
            });
        }
        y = row.rect.bottom() + 4.0;
        let row = rule(
            ui,
            y,
            crate::strings::RULE_PUBLIC_SURFACE,
            rules.public_surface_only,
            false,
        );
        if row.clicked() {
            *action = Some(WorkAction::SetRules {
                shown: rules.clone(),
                rules: Rules {
                    public_surface_only: !rules.public_surface_only,
                    ..rules.clone()
                },
            });
        }
        y = row.rect.bottom();
        let hint_rect = draw::paint_galley(ui, pos2(x + indent, y), Align2::LEFT_TOP, hint);
        draw::announce(ui, hint_rect, Role::Label, &accepted);
        y = hint_rect.bottom() + 6.0;

        let field = Rect::from_min_size(pos2(x + indent, y), vec2(hint_w, size::FIELD_H));
        let response = draw::text_field(
            ui,
            pal,
            field,
            strings::PUBLIC_FOLDERS,
            &mut state.folders_text,
            true,
            self.keyboard,
        );
        if response.lost_focus() {
            let folders: Vec<String> = state
                .folders_text
                .split(',')
                .map(str::trim)
                .filter(|folder| !folder.is_empty())
                .map(str::to_owned)
                .collect();
            if folders != rules.public_folders {
                *action = Some(WorkAction::SetRules {
                    shown: rules.clone(),
                    rules: Rules {
                        public_folders: folders,
                        ..rules.clone()
                    },
                });
            }
        }
        y = field.bottom() + 8.0;

        let row = rule(ui, y, crate::strings::RULE_ALLOWED_USE, allowed_on, false);
        if row.clicked() {
            // The switch writes `enabled` and keeps the lists.
            let modules = rules
                .allowed_use
                .as_ref()
                .map(|allowed| allowed.modules.clone())
                .unwrap_or_default();
            *action = Some(WorkAction::SetRules {
                shown: rules.clone(),
                rules: Rules {
                    allowed_use: Some(AllowedUse {
                        enabled: !allowed_on,
                        modules,
                    }),
                    ..rules.clone()
                },
            });
        }
        y = row.rect.bottom();
        let lists_rect = draw::paint_galley(ui, pos2(x + indent, y), Align2::LEFT_TOP, lists_hint);
        draw::announce(ui, lists_rect, Role::Label, &lists);
        y = lists_rect.bottom() + 8.0;

        let row = rule(
            ui,
            y,
            crate::strings::RULE_OWN_TABLES,
            rules.own_tables_only,
            false,
        );
        if row.clicked() {
            *action = Some(WorkAction::SetRules {
                shown: rules.clone(),
                rules: Rules {
                    own_tables_only: !rules.own_tables_only,
                    ..rules.clone()
                },
            });
        }
        y = row.rect.bottom() + 8.0;

        let row = rule(ui, y, strings::RULE_FAIL_CI, rules.fail_ci, false);
        if row.clicked() {
            *action = Some(WorkAction::SetRules {
                shown: rules.clone(),
                rules: Rules {
                    fail_ci: !rules.fail_ci,
                    ..rules.clone()
                },
            });
        }
        y = row.rect.bottom();
        let exits_rect = draw::paint_galley(ui, pos2(x + indent, y), Align2::LEFT_TOP, exits_hint);
        draw::announce(ui, exits_rect, Role::Label, &exits);
        y = exits_rect.bottom() + 6.0;
        if copy
            .show(ui, pal, pos2(x + indent, y), self.keyboard)
            .clicked()
        {
            *action = Some(WorkAction::Copy {
                text: strings::CHECK_COMMAND.to_owned(),
                said: crate::strings::COPIED_COMMAND,
            });
        }
        rect.bottom()
    }

    // --- An app with many modules (S5.4) ---

    fn links_table(
        &self,
        ui: &mut Ui,
        y: f32,
        state: &mut BoundaryState,
        action: &mut Option<WorkAction>,
    ) -> f32 {
        let pal = self.pal;
        let rules = &self.app.rules;

        // Problems first, then the links with the most references.
        let wanted = state.filter.trim().to_lowercase();
        let mut links: Vec<&Link> = self
            .app
            .links
            .iter()
            .filter(|link| !state.problems_only || link.is_problem(rules))
            .filter(|link| {
                wanted.is_empty()
                    || [&link.from, &link.to].iter().any(|name| {
                        name.to_lowercase().contains(&wanted)
                            || self.code(name).to_lowercase().contains(&wanted)
                    })
            })
            .collect();
        links.sort_by(|a, b| {
            b.is_problem(rules)
                .cmp(&a.is_problem(rules))
                .then_with(|| b.refs.len().cmp(&a.refs.len()))
                .then_with(|| (&a.from, &a.to).cmp(&(&b.from, &b.to)))
        });

        // Above the table: the filter, the choice of links, and how many are shown.
        let field = Rect::from_min_size(
            pos2(self.left, y),
            vec2(240.0_f32.min(self.width * 0.4), size::CONTROL_H),
        );
        draw::text_field(
            ui,
            pal,
            field,
            strings::FILTER_LINKS,
            &mut state.filter,
            false,
            self.keyboard,
        );
        if state.filter.is_empty() {
            draw::paint_text(
                ui,
                pos2(field.left() + 9.0, field.center().y),
                Align2::LEFT_CENTER,
                strings::FILTER_LINKS,
                ty::BODY,
                pal.ink_3,
            );
        }
        let labels = [strings::ALL_LINKS, strings::PROBLEMS_ONLY];
        let (control, clicked) = draw::segmented(
            ui,
            pal,
            pos2(field.right() + 8.0, y),
            "links",
            &labels,
            usize::from(state.problems_only),
            self.keyboard,
        );
        if let Some(clicked) = clicked {
            state.problems_only = clicked == 1;
        }
        let problems = self.app.problem_links().count();
        let shown = strings::links_shown(self.app.links.len(), problems, links.len());
        draw::label(
            ui,
            pos2(control.right() + 12.0, control.center().y),
            Align2::LEFT_CENTER,
            &shown,
            ty::SECONDARY,
            pal.ink_2,
        );
        let top = y + size::CONTROL_H + 12.0;

        let table = Rect::from_min_size(
            pos2(self.left, top),
            vec2(
                self.width,
                size::TABLE_HEAD_H + links.len() as f32 * size::TABLE_ROW_H + 1.0,
            ),
        );
        draw::outlined(ui, table, radius::CONTROL, Color32::TRANSPARENT, pal.line_2);
        let from_x = table.left() + 14.0;
        let uses_x = (table.left() + table.width() * 0.30).round();
        let state_x = (table.left() + table.width() * 0.76).round();
        let files_right = state_x - 24.0;
        let refs_right = files_right - 64.0;
        let head_mid = table.top() + size::TABLE_HEAD_H / 2.0;
        for (x, align, label) in [
            (from_x, Align2::LEFT_CENTER, strings::COL_FROM),
            (uses_x, Align2::LEFT_CENTER, crate::strings::COL_USES),
            (refs_right, Align2::RIGHT_CENTER, strings::COL_REFS),
            (files_right, Align2::RIGHT_CENTER, crate::strings::COL_FILES),
            (state_x, Align2::LEFT_CENTER, strings::COL_STATE),
        ] {
            draw::label(ui, pos2(x, head_mid), align, label, ty::LABEL, pal.ink_2);
        }
        draw::hline(
            ui,
            table.left() + 1.0..table.right() - 1.0,
            table.top() + size::TABLE_HEAD_H - 1.0,
            pal.line_2,
        );

        let nav = draw::ListNav::new(ui, "links", links.len());
        for (i, link) in links.iter().enumerate() {
            let row_top = table.top() + size::TABLE_HEAD_H + i as f32 * size::TABLE_ROW_H;
            let row = Rect::from_min_max(
                pos2(table.left() + 1.0, row_top),
                pos2(table.right() - 1.0, row_top + size::TABLE_ROW_H),
            );
            let name = crate::strings::a_uses_b(&link.from, &link.to);
            let response = ui.interact(row, nav.id(i), nav.sense(i));
            nav.after(ui, i, &response);
            response.widget_info(|| WidgetInfo::labeled(Role::Row, true, &name));
            if response.hovered() {
                ui.painter().rect_filled(row, 0, pal.well);
            }
            if response.clicked() {
                *action = Some(WorkAction::ShowLink {
                    module: link.from.clone(),
                    other: link.to.clone(),
                });
            }
            if i + 1 < links.len() {
                draw::hline(ui, row.left()..row.right(), row.bottom() - 1.0, pal.line);
            }

            let mid = row.center().y;
            for (x, module) in [(from_x, &link.from), (uses_x, &link.to)] {
                let stamp_min = pos2(x, (mid - size::STAMP_H / 2.0).round());
                let state = StampState {
                    selected: false,
                    off: self.is_off(module),
                };
                let stamp = draw::stamp(ui, pal, stamp_min, self.code(module), state);
                draw::paint_text(
                    ui,
                    pos2(stamp.right() + 8.0, mid),
                    Align2::LEFT_CENTER,
                    module,
                    ty::BODY.with_face(Face::Sans600),
                    pal.ink,
                );
            }
            draw::paint_text(
                ui,
                pos2(refs_right, mid),
                Align2::RIGHT_CENTER,
                &link.refs.len().to_string(),
                ty::BODY,
                pal.ink,
            );
            draw::paint_text(
                ui,
                pos2(files_right, mid),
                Align2::RIGHT_CENTER,
                &link.files().to_string(),
                ty::BODY,
                pal.ink,
            );

            let internal = link.internal_files();
            let (word, color, bad) = if rules.no_circular_use && link.circular {
                (strings::CIRCULAR.to_owned(), pal.bad, true)
            } else if rules.public_surface_only && internal > 0 {
                (strings::n_files_read_internals(internal), pal.bad, true)
            } else if link.outside_allowed {
                (strings::OUTSIDE_LIST.to_owned(), pal.bad, true)
            } else {
                (crate::strings::GOOD.to_owned(), pal.good, false)
            };
            let mark = Rect::from_min_size(pos2(state_x, mid - 6.0), Vec2::splat(size::STATE_MARK));
            if bad {
                draw::mark_bad(
                    ui,
                    mark,
                    color,
                    if response.hovered() {
                        pal.well
                    } else {
                        pal.surface
                    },
                );
            } else {
                draw::mark_good(ui, mark, color);
            }
            draw::paint_text(
                ui,
                pos2(mark.right() + 5.0, mid),
                Align2::LEFT_CENTER,
                &word,
                ty::LABEL,
                color,
            );
        }

        let note = strings::many_modules(self.name, self.app.modules.len());
        let note_bottom = self.note(ui, table.bottom() + 12.0, &note);
        // The table lists links only; each read of tables is a note under it.
        let note_bottom = self.table_notes(ui, note_bottom + 12.0, None) - 12.0;
        // The rules, under the table.
        self.rules_box(
            ui,
            pos2(self.left, note_bottom + 12.0),
            self.width.min(560.0),
            state,
            action,
        )
    }
}

/// A connector of straight pieces from `from` to `to`: out, across at the middle,
/// in, with an arrow at `to`. A link that breaks a rule is 2 px in the problem
/// colour and carries the problem mark.
/// Returns where the problem mark goes; the caller paints it.
fn connector(
    ui: &Ui,
    pal: &Palette,
    from: Pos2,
    to: Pos2,
    problem: bool,
    light: Light,
) -> Option<Pos2> {
    let bend = ((from.x + to.x) / 2.0).round();
    connector_at(ui, pal, from, to, bend, problem, light)
}

/// A connector that turns at the x of `bend`. Returns where the problem mark goes.
fn connector_at(
    ui: &Ui,
    pal: &Palette,
    from: Pos2,
    to: Pos2,
    bend: f32,
    problem: bool,
    light: Light,
) -> Option<Pos2> {
    let (color, width) = line_of(pal, problem, light);
    let points = vec![
        from,
        pos2(bend, from.y),
        pos2(bend, to.y),
        pos2(to.x - 6.0, to.y),
    ];
    ui.painter()
        .add(Shape::line(points, Stroke::new(width, color)));
    arrow(ui, to, vec2(1.0, 0.0), color);
    problem.then(|| {
        if (from.y - to.y).abs() > 14.0 {
            pos2(bend, (from.y + to.y) / 2.0)
        } else {
            pos2(bend, to.y)
        }
    })
}

/// A straight vertical connector, for two modules in one column.
fn straight(ui: &Ui, pal: &Palette, from: Pos2, to: Pos2, problem: bool) {
    let (color, width) = line_of(pal, problem, Light::Plain);
    let direction = if to.y > from.y { 1.0 } else { -1.0 };
    ui.painter().line_segment(
        [from, pos2(to.x, to.y - 6.0 * direction)],
        Stroke::new(width, color),
    );
    arrow(ui, to, vec2(0.0, direction), color);
    if problem {
        problem_mark(ui, pal, pos2(from.x, (from.y + to.y) / 2.0));
    }
}

/// How a connector stands to the box under the pointer or with keyboard focus.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Light {
    /// No box is lit.
    Plain,
    /// The link of the lit box.
    Lit,
    /// Another link while a box is lit.
    Dim,
}

/// A link that breaks a rule keeps its colour and width when it is dimmed, so that
/// a hover never hides a broken rule (docs/deviations.md, S90).
fn line_of(pal: &Palette, problem: bool, light: Light) -> (Color32, f32) {
    match (problem, light) {
        (true, _) => (pal.bad, stroke::PROBLEM_LINK),
        (false, Light::Plain) => (pal.ink_2, stroke::HAIRLINE),
        // As wide as the outline of the selected box.
        (false, Light::Lit) => (pal.ink, 1.5),
        (false, Light::Dim) => (pal.ink_3, stroke::HAIRLINE),
    }
}

/// A filled arrow head whose tip is at `tip`, pointing along `direction`.
fn arrow(ui: &Ui, tip: Pos2, direction: Vec2, color: Color32) {
    let back = tip - direction * 7.0;
    let side = vec2(-direction.y, direction.x) * 3.5;
    ui.painter().add(Shape::convex_polygon(
        vec![tip, back + side, back - side],
        color,
        Stroke::NONE,
    ));
}

/// The problem mark on a line, with the surface colour around it so that the line stops at it.
fn problem_mark(ui: &Ui, pal: &Palette, center: Pos2) {
    let center = pos2(center.x.round(), center.y.round());
    ui.painter().rect_filled(
        Rect::from_center_size(center, Vec2::splat(14.0)),
        0,
        pal.surface,
    );
    draw::mark_bad(
        ui,
        Rect::from_center_size(center, Vec2::splat(size::STATE_MARK)),
        pal.bad,
        pal.surface,
    );
}
