//! The ways a game can be started (`ways.*`): the arrow beside Play lists them, and this part of the
//! game's settings says which one Play takes and adds or changes one's own: another program, other
//! arguments. A row's right-click menu starts it, picks it, edits and removes it.

use crate::controls::{self, Off as _};
use crate::downloads::error_note;
use crate::fade;
use crate::game_about::{self, About, Fresh, Part};
use crate::help::{self, Label};
use crate::i18n::{t, tf};
use crate::menus;
use crate::panels::radio;
use crate::theme;
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::menu::PopupMenu;
use gpui_kit::component::{Icon, IconName, Sizable as _};
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, ElementId, Entity, FontWeight, IntoElement,
    ParentElement, Render, SharedString, WeakEntity, Window, div, prelude::*, px,
};
use serde::Deserialize;
use serde_json::{Value, json};

/// One way to start a game (`ways.list`).
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct Way {
    pub id: String,
    pub name: String,
    pub detail: String,
    pub own: bool,
    pub default: bool,
    /// An own way's program as kept, and its arguments: what editing starts from.
    pub program: Option<String>,
    pub args: Vec<String>,
}

/// The form that adds a way, or changes one of your own.
#[derive(Clone, Debug, PartialEq)]
enum Form {
    Closed,
    New,
    /// By its id.
    Change(String),
}

/// Arguments as the box takes them back: one with spaces in it, or an empty one, in quotes.
fn typed(args: &[String]) -> String {
    let quoted = |a: &String| match a.is_empty() || a.contains(char::is_whitespace) {
        true => format!("\"{a}\""),
        false => a.clone(),
    };
    args.iter().map(quoted).collect::<Vec<_>>().join(" ")
}

/// The ways of one game, on a card.
pub struct Ways {
    about: Entity<About>,
    /// None: on their way.
    ways: Option<Vec<Way>>,
    form: Form,
    /// The one of your own whose removal was asked for: it asks first.
    removing: Option<String>,
    new_name: Entity<InputState>,
    program: Entity<InputState>,
    args: Entity<InputState>,
    error: Option<String>,
    busy: bool,
}

impl Ways {
    pub fn new(about: &Entity<About>, window: &mut Window, cx: &mut App) -> Entity<Ways> {
        let mut input =
            |hint: &'static str| cx.new(|cx| InputState::new(window, cx).placeholder(hint));
        let (new_name, program, args) = (
            input(t("ways-name-hint")),
            input(t("ways-program-hint")),
            // an argument, as typed
            input("-skipintro"),
        );
        game_about::part(about, cx, |cx| {
            // the button waits for a name
            cx.observe(&new_name, |_, _, cx| cx.notify()).detach();
            cx.subscribe(about, |this: &mut Ways, _, _: &Fresh, cx| this.load(cx))
                .detach();
            let ways = Ways {
                about: about.clone(),
                ways: None,
                form: Form::Closed,
                removing: None,
                new_name,
                program,
                args,
                error: None,
                busy: false,
            };
            ways.load(cx);
            ways
        })
    }

    pub fn part(this: &Entity<Self>, cx: &App) -> Part {
        let rows = this.read(cx).ways.as_ref().map_or(1, Vec::len) + 1;
        Part::new(
            this.clone(),
            rows,
            &[t("ways-title"), t("ways-pick"), t("ways-find")],
        )
    }

    fn load(&self, cx: &mut Context<Self>) {
        game_about::ask(&self.about, "ways.list", cx, |this: &mut Ways, r, _| {
            this.took(r, false)
        });
    }

    /// Runs one of the actions; each gives the list as it is then. `closes`: the form's job is done
    /// when it works.
    fn act(&mut self, action: &'static str, input: Value, closes: bool, cx: &mut Context<Self>) {
        self.busy = true;
        game_about::act(
            &self.about,
            action,
            input,
            cx,
            move |this: &mut Ways, r, _| this.took(r, closes),
        );
        cx.notify();
    }

    fn took(&mut self, r: Result<Vec<Way>, String>, closes: bool) {
        self.busy = false;
        match r {
            Ok(w) => {
                self.ways = Some(w);
                if closes {
                    self.form = Form::Closed;
                }
                self.error = None;
            }
            Err(e) => self.error = Some(e),
        }
    }

    fn way(&self, id: &str) -> Option<&Way> {
        self.ways.iter().flatten().find(|w| w.id == id)
    }

    /// Opens the form: empty, or with a way's own words in it.
    fn open(&mut self, form: Form, window: &mut Window, cx: &mut Context<Self>) {
        let way = match &form {
            Form::Change(id) => self.way(id).cloned(),
            _ => None,
        };
        let way = way.unwrap_or_default();
        let program = way.program.clone().unwrap_or_default();
        for (input, text) in [
            (&self.new_name, way.name.clone()),
            (&self.program, program),
            (&self.args, typed(&way.args)),
        ] {
            input.update(cx, |i, cx| i.set_value(text, window, cx));
        }
        self.new_name.update(cx, |n, cx| n.focus(window, cx));
        self.form = form;
        self.removing = None;
        self.error = None;
        cx.notify();
    }

    /// Adds what the form says, or changes the way it was opened on.
    fn save(&mut self, cx: &mut Context<Self>) {
        let text = |i: &Entity<InputState>| i.read(cx).value().trim().to_string();
        let (name, program, args) = (text(&self.new_name), text(&self.program), text(&self.args));
        // arguments left as they were stay as they were
        let args = match &self.form {
            Form::Change(id) => self.way(id).filter(|w| typed(&w.args) == args),
            _ => None,
        }
        .map_or_else(|| ludrift_core::text::words(&args), |w| w.args.clone());
        let mut input = json!({
            "name": name,
            "program": (!program.is_empty()).then_some(program),
            "args": args,
        });
        let action = match &self.form {
            Form::Change(id) => {
                input["way"] = id.clone().into();
                "ways.change"
            }
            _ => "ways.add",
        };
        self.act(action, input, true, cx);
    }

    fn make_default(&mut self, way: String, cx: &mut Context<Self>) {
        self.act("ways.default", json!({ "way": way }), false, cx);
    }

    fn ask_remove(&mut self, way: String, cx: &mut Context<Self>) {
        self.removing = Some(way);
        cx.notify();
    }

    /// Removes the one that was asked about. A form open on another stays as it is.
    fn remove(&mut self, cx: &mut Context<Self>) {
        if let Some(way) = self.removing.take() {
            self.act("ways.remove", json!({ "way": way }), false, cx);
        }
    }

    fn remove_question(&self, w: &Way, cx: &mut Context<Self>) -> AnyElement {
        help::question(
            tf("ways-remove-ask", &[("way", w.name.as_str().into())]),
            controls::button("way-remove-no")
                .label(t("ways-cancel"))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.removing = None;
                    cx.notify();
                })),
            controls::button("way-remove-yes")
                .label(t("ways-remove"))
                .on_click(cx.listener(|this, _, _, cx| this.remove(cx))),
        )
    }

    /// Starts the game this way, as Play's arrow does.
    fn start(&mut self, way: String, cx: &mut Context<Self>) {
        let id = self.about.read(cx).id;
        game_about::in_library(&self.about, cx, |l, cx| l.launch_way(id, Some(way), cx));
    }

    /// Takes the program from the desktop's file picker, as seen from the game's folder when it's in
    /// there.
    fn pick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(gpui_kit::PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(t("ways-choose-prompt").into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(answer) = picked.await else { return };
            this.update_in(cx, |this, window, cx| {
                match answer {
                    Ok(Some(paths)) => {
                        let Some(path) = paths.into_iter().next() else {
                            return;
                        };
                        let inside = this
                            .about
                            .read(cx)
                            .folder()
                            .and_then(|f| path.strip_prefix(f).ok())
                            .map(|p| p.display().to_string());
                        let shown = inside.unwrap_or_else(|| path.display().to_string());
                        this.program
                            .update(cx, |p, cx| p.set_value(shown, window, cx));
                        // a name to begin with
                        if this.new_name.read(cx).value().trim().is_empty() {
                            let stem = path.file_stem().unwrap_or_default().to_string_lossy();
                            this.new_name
                                .update(cx, |n, cx| n.set_value(stem.to_string(), window, cx));
                        }
                    }
                    Ok(None) => {}
                    Err(e) => {
                        this.error =
                            Some(tf("ways-picker-failed", &[("error", e.to_string().into())]))
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn row(&self, w: &Way, alone: bool, cx: &mut Context<Self>) -> AnyElement {
        if self.form == Form::Change(w.id.clone()) {
            return self.fields(cx);
        }
        let (pick, gone, changed) = (w.id.clone(), w.id.clone(), w.id.clone());
        let row = div()
            .id(ElementId::from(SharedString::from(format!("way-{}", w.id))))
            .flex()
            .items_center()
            .gap_3()
            .min_h(px(48.))
            .px_3()
            .py_2()
            .border_t_1()
            .border_color(theme::edge())
            // nothing to pick when it's the only one
            .when(!alone, |d| {
                d.cursor_pointer()
                    .hover(|s| s.bg(theme::hover()))
                    .child(radio(w.default))
                    .on_click(
                        cx.listener(move |this, _, _, cx| this.make_default(pick.clone(), cx)),
                    )
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .child(
                        controls::line(
                            SharedString::from(format!("way-name-{}", w.id)),
                            w.name.clone(),
                        )
                        .text_sm()
                        .font_weight(FontWeight::MEDIUM),
                    )
                    .when(!w.detail.is_empty(), |d| {
                        d.child(
                            controls::line(
                                SharedString::from(format!("way-detail-{}", w.id)),
                                w.detail.clone(),
                            )
                            .path()
                            .text_xs()
                            .font_family(theme::mono_font())
                            .text_color(theme::text_dim()),
                        )
                    }),
            )
            .when(w.own, |d| {
                d.child(
                    controls::button(SharedString::from(format!("way-change-{}", w.id)))
                        .ghost()
                        .small()
                        .icon(Icon::new(Lucide::Pencil))
                        .tooltip(t("ways-edit"))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.open(Form::Change(changed.clone()), window, cx)
                        })),
                )
                .child(
                    controls::button(SharedString::from(format!("way-gone-{}", w.id)))
                        .ghost()
                        .small()
                        .icon(Icon::new(Lucide::Trash))
                        .tooltip(t("ways-remove"))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.ask_remove(gone.clone(), cx)
                        })),
                )
            });
        let (this, way) = (cx.entity().downgrade(), w.clone());
        let row = menus::context(row, move |menu, _, cx| {
            way_menu(menu, &this, &way, alone, cx)
        });
        let asked = (self.removing.as_ref() == Some(&w.id)).then(|| self.remove_question(w, cx));
        div().child(row).children(asked).into_any_element()
    }

    /// The boxes of the form: a way's name, program and arguments.
    fn fields(&self, cx: &mut Context<Self>) -> AnyElement {
        let changing = matches!(self.form, Form::Change(_));
        let line = |id: &'static str, label: &'static str, help: &'static str, field| {
            let field: AnyElement = field;
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .w(px(110.))
                        .flex_none()
                        .text_color(theme::text_dim())
                        .child(Label::new(id, label).help(help)),
                )
                .child(div().flex_1().min_w_0().child(field))
        };
        div()
            .flex()
            .flex_col()
            .gap_2()
            .p_3()
            .border_t_1()
            .border_color(theme::edge())
            .child(line(
                "way-label-name",
                t("ways-name"),
                "",
                Input::new(&self.new_name).small().into_any_element(),
            ))
            .child(
                line(
                    "way-label-program",
                    t("ways-program"),
                    t("ways-program-help"),
                    Input::new(&self.program).small().into_any_element(),
                )
                .child(
                    controls::button("way-choose")
                        .small()
                        .label(t("ways-choose"))
                        .on_click(cx.listener(|this, _, window, cx| this.pick(window, cx))),
                ),
            )
            .child(line(
                "way-label-arguments",
                t("ways-arguments"),
                t("ways-arguments-help"),
                Input::new(&self.args).small().into_any_element(),
            ))
            .child(
                div()
                    .text_xs()
                    .text_color(theme::text_dim())
                    .child(t("ways-runs-with")),
            )
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(
                        controls::button("way-cancel")
                            .ghost()
                            .small()
                            .label(t("ways-cancel"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.form = Form::Closed;
                                this.error = None;
                                cx.notify();
                            })),
                    )
                    .child(
                        controls::button("way-add")
                            .primary()
                            .small()
                            .label(match changing {
                                true => t("ways-save"),
                                false => t("ways-add"),
                            })
                            .loading(self.busy)
                            .off(self.busy || self.new_name.read(cx).value().trim().is_empty())
                            .on_click(cx.listener(|this, _, _, cx| this.save(cx))),
                    ),
            )
            .into_any_element()
    }
}

impl Render for Ways {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let list = self.ways.clone().map(|ways| {
            let alone = ways.len() == 1;
            help::rows()
                .when(!alone, |d| {
                    d.child(help::note(t("ways-pick"), theme::text_dim()))
                })
                .children(ways.iter().map(|w| self.row(w, alone, cx)))
                .into_any_element()
        });
        let end = match self.form {
            Form::New => Some(self.fields(cx)),
            Form::Change(_) => None,
            Form::Closed => Some(help::plain(
                controls::button("way-new")
                    // its own margin in the row's
                    .ml(px(-8.))
                    .ghost()
                    .small()
                    .icon(IconName::Plus)
                    .label(t("ways-add-own"))
                    .on_click(cx.listener(|this, _, window, cx| this.open(Form::New, window, cx))),
            )),
        };
        help::group(
            t("ways-title"),
            div()
                .flex()
                .flex_col()
                // (a list that didn't come has the reason in its place)
                .when(list.is_some() || self.error.is_none(), |d| {
                    d.child(fade::swap("ways", list, || game_about::bones(1)))
                })
                .children(end)
                .children(error_note(self.error.as_ref())),
        )
    }
}

/// A way's menu: start it, make it what Play starts, edit it, copy its command, remove it.
fn way_menu(
    menu: PopupMenu,
    this: &WeakEntity<Ways>,
    way: &Way,
    alone: bool,
    cx: &App,
) -> PopupMenu {
    let Some(me) = this.upgrade() else {
        return menu;
    };
    let busy = me.read(cx).about.read(cx).busy();
    type Run = fn(&mut Ways, String, &mut Window, &mut Context<Ways>);
    let item = |icon: Lucide, words: &'static str, danger: bool, run: Run| {
        let (this, id) = (this.clone(), way.id.clone());
        controls::menu_item(Icon::new(icon), t(words), danger).on_click(move |_, window, cx| {
            let id = id.clone();
            this.update(cx, |t, cx| run(t, id, window, cx)).ok();
        })
    };
    let mut menu = menu;
    if !busy {
        let start: Run = |t, id, _, cx| t.start(id, cx);
        menu = menu.item(item(Lucide::Play, "ways-start", false, start));
    }
    if !way.default && !alone {
        let pick: Run = |t, id, _, cx| t.make_default(id, cx);
        menu = menu.item(item(Lucide::Check, "ways-make-default", false, pick));
    }
    if way.own {
        let edit: Run = |t, id, window, cx| t.open(Form::Change(id), window, cx);
        menu = menu.item(item(Lucide::Pencil, "ways-edit", false, edit));
    }
    if !way.detail.is_empty() {
        menu = menu.item(menus::copy_item(t("ways-copy"), way.detail.clone()));
    }
    if way.own {
        let gone: Run = |t, id, _, cx| t.ask_remove(id, cx);
        let gone = item(Lucide::Trash, "ways-remove-dots", true, gone);
        menu = menu.separator().item(gone);
    }
    menu
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::HeadlessAppContext;
    use std::sync::Arc;

    #[test]
    fn removing_one_asks_and_leaves_an_open_form() {
        let text = gpui_kit::platform::current_platform(true).text_system();
        let mut cx = HeadlessAppContext::new(text);
        cx.update(gpui_kit::init);
        let engine = Arc::new(ludrift_core::Engine::builder().build().unwrap());
        let mut ways = None;
        let size = gpui_kit::size(px(600.), px(400.));
        cx.open_window(size, |window, cx| {
            let library = cx.new(|_| crate::data::Library::empty(engine));
            let game = (1, "A game".to_string());
            let about = cx.new(|cx| About::new(game, &library, WeakEntity::new_invalid(), cx));
            ways = Some(Ways::new(&about, window, cx));
            cx.new(|_| gpui_kit::Empty)
        })
        .unwrap();
        let ways = ways.unwrap();
        ways.update(&mut cx, |w, cx| {
            let own = |id: &str| Way {
                id: id.into(),
                own: true,
                ..Way::default()
            };
            w.ways = Some(vec![own("own-1"), own("own-2")]);
            w.form = Form::Change("own-2".into());
            w.ask_remove("own-1".into(), cx);
            // only asked for yet
            assert!(!w.busy);
            assert_eq!(w.removing.as_deref(), Some("own-1"));
            w.remove(cx);
            assert!(w.busy);
            assert_eq!(w.removing, None);
            assert_eq!(w.form, Form::Change("own-2".into()));
        });
    }

    #[test]
    fn arguments_go_back_into_the_box_as_typed() {
        let args: Vec<String> = ["-mod", "a b", "", "-x=1"].map(Into::into).into();
        let text = typed(&args);
        assert_eq!(text, "-mod \"a b\" \"\" -x=1");
        assert_eq!(ludrift_core::text::words(&text), args);
        assert_eq!(typed(&[]), "");
    }
}
