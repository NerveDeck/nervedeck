//! The names offered under a field while one is typed in it: the installed apps, or the tags there are.

use std::path::Path;
use std::rc::Rc;

use futures::future::Shared;
use futures::FutureExt as _;
use gpui_kit::component::input::InputState;
use gpui_kit::component::list::{ListDelegate, ListItem, ListState};
use gpui_kit::component::IndexPath;
use gpui_kit::*;
use nervedeck_api::Request;
use serde_json::{json, Value};

use crate::engine::ask;

/// The apps that are installed, as the engine lists them: `{ label, value, … }`.
pub type Installed = Rc<Vec<Value>>;

type Looking = Shared<Task<Result<Installed, String>>>;

#[derive(Default)]
struct Found(Option<Looking>);

impl Global for Found {}

/// Looked for once, unless that failed.
pub fn installed(cx: &mut App) -> Looking {
    if let Some(found) = &cx.default_global::<Found>().0 {
        return found.clone();
    }
    let answer = ask::<String>(Request::ListInstalledApps {}, cx);
    let looking = cx.spawn(async move |cx| {
        let apps = answer.await.and_then(|text| serde_json::from_str(&text).map_err(|e| e.to_string()));
        if apps.is_err() {
            cx.update(|cx| cx.default_global::<Found>().0 = None);
        }
        apps.map(Rc::new)
    });
    let looking = looking.shared();
    cx.default_global::<Found>().0 = Some(looking.clone());
    looking
}

/// What an app is called that the engine knows by `id`: the name of its file, or of the one it is started by.
pub fn name_of(id: &str, installed: &[Value]) -> Option<SharedString> {
    let is_it = |app: &&Value| {
        let file = Path::new(app["value"].as_str().unwrap_or_default());
        [file.file_name(), file.file_stem()].into_iter().flatten().any(|name| name.eq_ignore_ascii_case(id))
    };
    Some(installed.iter().find(is_it)?["label"].as_str()?.to_owned().into())
}

pub struct Names {
    input: Entity<InputState>,
    /// What has them: each a `label`, and whatever else it is. None until the apps are here.
    all: Option<Installed>,
    /// Those with what is typed in their name.
    found: Vec<usize>,
    at: Option<IndexPath>,
    /// The field is for one more then, not for what was chosen.
    more: bool,
}

impl Names {
    /// The installed apps.
    pub fn apps(input: Entity<InputState>, window: &mut Window, cx: &mut App) -> Entity<ListState<Self>> {
        let list = cx.new(|cx| ListState::new(Self { input, all: None, found: Vec::new(), at: None, more: false }, window, cx));
        // Before anything is typed, so that a name is known as the app's.
        list.update(cx, |_, cx| Self::look(String::new(), cx).detach());
        list
    }

    /// Some names, to add one after the other.
    pub fn of(names: &[String], input: Entity<InputState>, window: &mut Window, cx: &mut App) -> Entity<ListState<Self>> {
        cx.new(|cx| {
            let mut offered = Self { input, all: None, found: Vec::new(), at: None, more: true };
            offered.set(names);
            ListState::new(offered, window, cx)
        })
    }

    /// Offer these from now on.
    pub fn set(&mut self, names: &[String]) {
        self.all = Some(Rc::new(names.iter().map(|name| json!({ "label": name })).collect()));
        self.find("");
    }

    pub fn row(&self, row: usize) -> Option<&Value> {
        self.all.as_ref()?.get(*self.found.get(row)?)
    }

    pub fn named(&self, name: &str) -> Option<&Value> {
        self.all.as_ref()?.iter().find(|one| one["label"] == name)
    }

    /// Get to know the apps, and find those with `query` in their name.
    fn look(query: String, cx: &mut Context<ListState<Self>>) -> Task<()> {
        let apps = installed(cx);
        cx.spawn(async move |this, cx| {
            let apps = apps.await;
            drop(this.update(cx, |list, cx| {
                let this = list.delegate_mut();
                this.all = Some(apps.inspect_err(|e| log::warn!("The installed apps aren't known: {e}")).unwrap_or_default());
                this.find(&query);
                cx.notify();
            }));
        })
    }

    fn find(&mut self, text: &str) {
        let words: Vec<String> = text.split_whitespace().map(str::to_lowercase).collect();
        let has = |one: &Value| {
            let name = one["label"].as_str().unwrap_or_default().to_lowercase();
            words.iter().all(|word| name.contains(word))
        };
        self.found = self.all.iter().flat_map(|all| all.iter().enumerate()).filter(|(_, one)| has(one)).map(|(n, _)| n).collect();
    }

    fn label(&self, at: IndexPath) -> Option<SharedString> {
        Some(self.row(at.row)?["label"].as_str().unwrap_or_default().to_owned().into())
    }
}

impl ListDelegate for Names {
    type Item = ListItem;

    fn perform_search(&mut self, query: &str, _: &mut Window, cx: &mut Context<ListState<Self>>) -> Task<()> {
        if self.all.is_none() {
            return Self::look(query.to_owned(), cx);
        }
        self.find(query);
        Task::ready(())
    }

    fn items_count(&self, _: usize, _: &App) -> usize {
        self.found.len()
    }

    fn render_item(&mut self, at: IndexPath, _: &mut Window, _: &mut Context<ListState<Self>>) -> Option<ListItem> {
        Some(ListItem::new(at.row).text_sm().child(div().truncate().child(self.label(at)?)))
    }

    fn item_accessibility_label(&self, at: IndexPath, _: &App) -> Option<SharedString> {
        self.label(at)
    }

    fn set_selected_index(&mut self, at: Option<IndexPath>, _: &mut Window, _: &mut Context<ListState<Self>>) {
        self.at = at;
    }

    /// Only the text here: the form hears which one it is from the list.
    fn confirm(&mut self, _: bool, window: &mut Window, cx: &mut Context<ListState<Self>>) {
        if let Some(name) = self.at.and_then(|at| self.label(at)) {
            let name = if self.more { SharedString::default() } else { name };
            self.input.update(cx, |input, cx| input.set_value(name, window, cx));
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    #[test]
    fn an_app_is_known_by_its_file() {
        let installed = [json!({ "label": "Kate", "value": "/usr/share/applications/org.kde.kate.desktop" }), json!({ "label": "Code", "value": "/opt/Code.exe" })];
        let name = |id: &str| super::name_of(id, &installed).map(|name| name.to_string());
        assert_eq!(["org.kde.kate", "code.exe", "kate"].map(name), [Some("Kate".to_owned()), Some("Code".to_owned()), None]);
    }
}
