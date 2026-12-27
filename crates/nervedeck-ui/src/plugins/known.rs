//! The plugins there are: those that are installed, and those the registry and the community's catalogue have.

use nervedeck_api::{CommunityPlugin, RegistryPlugin};
use nervedeck_core::plugin::version_newer;
use serde::de::DeserializeOwned;
use serde_json::Value;

/// One of the actions of an installed plugin.
#[derive(Debug, Clone, PartialEq)]
pub struct Action {
    pub label: String,
    pub icon: Option<String>,
    pub dial: bool,
    /// Why it can't be used here.
    pub disabled: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Installed {
    pub id: String,
    pub name: String,
    pub version: Option<String>,
    pub author: Option<String>,
    pub description: Option<String>,
    pub icon: Option<String>,
    /// It runs from the folder it is made in.
    pub unpacked: bool,
    pub actions: Vec<Action>,
}

/// A plugin, by everything that is known of it.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Plugin {
    pub installed: Option<Installed>,
    pub offer: Option<RegistryPlugin>,
    pub community: Option<CommunityPlugin>,
}

/// Where its icon is.
#[derive(Debug, PartialEq)]
pub enum Picture<'a> {
    Icon(&'a str),
    /// The registry knows, by this UUID.
    Registry(&'a str),
    None,
}

/// Those in the engine's catalog (`GetPlugins`), by their names.
pub fn installed(catalog: &Value) -> Vec<Installed> {
    let text = |of: &Value, key: &str| of[key].as_str().map(str::trim).filter(|text| !text.is_empty()).map(str::to_owned);
    let plugins = catalog["plugins"].as_array().into_iter().flatten().filter_map(|plugin| {
        let of = &plugin["manifest"];
        let id = text(of, "id")?;
        let actions = plugin["actions"]["actions"].as_array().into_iter().flatten().filter_map(|action| {
            Some(Action { label: text(action, "label").or_else(|| text(action, "id"))?, icon: text(action, "icon"), dial: action["type"] == "dial", disabled: text(action, "disabled") })
        });
        Some(Installed {
            name: text(of, "name").unwrap_or_else(|| id.clone()),
            version: text(of, "version"),
            author: text(of, "author"),
            description: text(of, "description"),
            icon: text(of, "icon"),
            unpacked: plugin["unpacked"] == true,
            actions: actions.collect(),
            id,
        })
    });
    let mut plugins: Vec<_> = plugins.collect();
    plugins.sort_by_key(|plugin| plugin.name.to_lowercase());
    plugins
}

/// A list the engine gives as JSON text. An entry that can't be read is left out, not the list.
pub fn read<T: DeserializeOwned>(text: &str) -> Result<Vec<T>, String> {
    let all: Vec<Value> = serde_json::from_str(text).map_err(|e| e.to_string())?;
    let read = |entry: Value| {
        let name = entry["name"].to_string();
        serde_json::from_value(entry).inspect_err(|e| log::warn!("The plugin {name} can't be read: {e}")).ok()
    };
    Ok(all.into_iter().filter_map(read).collect())
}

/// There is a download for this system.
pub fn is_here(offer: &RegistryPlugin) -> bool {
    offer.platforms.iter().any(|system| system == std::env::consts::OS)
}

impl Plugin {
    pub fn id(&self) -> &str {
        let offered = || self.offer.as_ref().map(|offer| &*offer.id).or(self.community.as_ref().map(|plugin| &*plugin.id));
        self.installed.as_ref().map(|plugin| &*plugin.id).or_else(offered).unwrap_or_default()
    }

    pub fn name(&self) -> &str {
        let offered = || self.offer.as_ref().map(|offer| &*offer.name).or(self.community.as_ref().map(|plugin| &*plugin.name));
        self.installed.as_ref().map(|plugin| &*plugin.name).or_else(offered).unwrap_or_default()
    }

    /// What it is for, in a line or two.
    pub fn summary(&self) -> &str {
        let offer = self.offer.as_ref().and_then(|offer| offer.summary.as_deref().or(offer.description.as_deref()));
        let installed = self.installed.as_ref().and_then(|plugin| plugin.description.as_deref());
        offer.or(installed).or(self.community.as_ref().map(|plugin| &*plugin.description)).unwrap_or_default()
    }

    pub fn author(&self) -> &str {
        let offered = || self.offer.as_ref().and_then(|offer| offer.author.as_deref()).or(self.community.as_ref().map(|plugin| &*plugin.author));
        self.installed.as_ref().and_then(|plugin| plugin.author.as_deref()).or_else(offered).unwrap_or_default()
    }

    /// The one that is installed, or else the one there is.
    pub fn version(&self) -> Option<&str> {
        match &self.installed {
            Some(plugin) => plugin.version.as_deref(),
            None => self.offer.as_ref().map(|offer| &*offer.version),
        }
        .map(short)
    }

    /// Where its source is, on the web.
    pub fn source(&self) -> Option<&str> {
        let address = self.offer.as_ref().and_then(|offer| offer.repository_url.as_deref()).or(self.community.as_ref().map(|plugin| &*plugin.repository));
        address.filter(|address| address.starts_with("https://"))
    }

    pub fn picture(&self) -> Picture<'_> {
        match (&self.installed, &self.offer) {
            (Some(Installed { icon: Some(icon), .. }), _) => Picture::Icon(icon),
            (_, Some(offer)) => Picture::Registry(&offer.uuid),
            _ => Picture::None,
        }
    }

    /// The version it can be updated to. One that runs from its folder is up to whoever makes it.
    pub fn update(&self) -> Option<&str> {
        let (plugin, offer) = (self.installed.as_ref()?, self.offer.as_ref()?);
        let newer = !plugin.unpacked && is_here(offer) && version_newer(&offer.version, plugin.version.as_deref()?);
        newer.then_some(&offer.version)
    }

    /// Whether every word of `text` is in what is known of it.
    pub fn is_found(&self, text: &str) -> bool {
        let tags = self.offer.as_ref().map(|offer| offer.tags.join(" ")).unwrap_or_default();
        let all = [self.name(), self.author(), self.summary(), &tags].join(" ").to_lowercase();
        text.to_lowercase().split_whitespace().all(|word| all.contains(word))
    }
}

/// `2.0.0` for `2.0.0.0`: a manifest has four parts, everything else says three.
fn short(version: &str) -> &str {
    match version.strip_suffix(".0") {
        Some(three) if three.matches('.').count() == 2 => three,
        _ => version,
    }
}

/// What to offer first: what the registry recommends, then in its order.
pub fn offered(offers: &[RegistryPlugin]) -> Vec<&RegistryPlugin> {
    let mut offers: Vec<_> = offers.iter().filter(|offer| is_here(offer)).collect();
    offers.sort_by_key(|offer| !offer.featured);
    offers
}

/// The kinds of plugins there are most of, at most ten.
pub fn kinds(offers: &[RegistryPlugin]) -> Vec<String> {
    let mut kinds: Vec<(&String, usize)> = Vec::new();
    for tag in offers.iter().filter(|offer| is_here(offer)).flat_map(|offer| &offer.tags) {
        match kinds.iter_mut().find(|(kind, _)| *kind == tag) {
            Some((_, count)) => *count += 1,
            None => kinds.push((tag, 1)),
        }
    }
    kinds.retain(|(_, count)| *count > 1);
    kinds.sort_by_key(|(_, count)| std::cmp::Reverse(*count));
    kinds.into_iter().take(10).map(|(kind, _)| kind.clone()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn offer(id: &str, version: &str, more: Value) -> RegistryPlugin {
        let mut offer = json!({ "id": id, "uuid": id, "name": id, "summary": null, "version": version, "platforms": [std::env::consts::OS] });
        offer.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        serde_json::from_value(offer).unwrap()
    }

    fn here(version: &str, unpacked: bool) -> Installed {
        let catalog = json!({ "plugins": [{ "manifest": { "id": "obs", "name": "OBS", "version": version }, "unpacked": unpacked, "actions": { "actions": [] } }] });
        installed(&catalog).remove(0)
    }

    #[test]
    fn the_catalog_is_read_by_name() {
        let actions = json!([{ "id": "a", "label": "Record", "icon": "mic", "type": "key" }, { "id": "b", "type": "dial", "disabled": "Only on Windows" }]);
        let catalog = json!({ "plugins": [{ "manifest": { "id": "z", "name": "zebra", "description": " " } }, { "manifest": { "id": "o", "name": "OBS" }, "actions": { "actions": actions } }, { "manifest": {} }] });
        let plugins = installed(&catalog);
        assert_eq!(plugins.iter().map(|plugin| &*plugin.name).collect::<Vec<_>>(), ["OBS", "zebra"]);
        assert_eq!((plugins[0].actions[0].dial, &*plugins[0].actions[1].label, plugins[0].actions[1].dial), (false, "b", true));
        assert_eq!((plugins[1].description.clone(), plugins[0].actions[1].disabled.as_deref()), (None, Some("Only on Windows")));
    }

    #[test]
    fn one_entry_that_cant_be_read_doesnt_empty_the_list() {
        let text = json!([{ "id": "a", "uuid": "a", "name": "A", "version": "1.0.0" }, { "id": "b", "name": "B" }, 5]).to_string();
        assert_eq!(read::<RegistryPlugin>(&text).unwrap().len(), 1);
        assert!(read::<RegistryPlugin>("<html>").is_err());
    }

    #[test]
    fn an_update_is_a_newer_version_for_this_system() {
        let with = |installed: Installed, offer: RegistryPlugin| Plugin { installed: Some(installed), offer: Some(offer), community: None };
        let update = |have: &str, there: &str| with(here(have, false), offer("obs", there, json!({}))).update().map(str::to_owned);
        assert_eq!(update("2.0.0.0", "2.0.1"), Some("2.0.1".into()));
        assert_eq!((update("2.0.0.0", "2.0.0"), update("2.1.0", "2.0.0")), (None, None));
        assert_eq!(with(here("1.0.0", true), offer("obs", "2.0.0", json!({}))).update(), None, "it runs from its folder");
        assert_eq!(with(here("1.0.0", false), offer("obs", "2.0.0", json!({ "platforms": ["amiga"] }))).update(), None);
        assert_eq!(Plugin { installed: Some(here("1.0.0", false)), ..Default::default() }.update(), None);
    }

    #[test]
    fn what_is_installed_counts_before_what_is_offered() {
        let offer = offer("obs", "2.0.0", json!({ "name": "OBS Studio", "summary": "Stream", "author": "Ada", "tags": ["Video"], "repositoryUrl": "http://a" }));
        let new = Plugin { offer: Some(offer.clone()), ..Default::default() };
        assert_eq!((new.name(), new.version(), new.author(), new.picture()), ("OBS Studio", Some("2.0.0"), "Ada", Picture::Registry("obs")));
        assert_eq!(new.source(), None, "only a safe address");
        let have = Plugin { installed: Some(here("1.0.0.0", false)), offer: Some(offer), community: None };
        assert_eq!((have.name(), have.version(), have.summary()), ("OBS", Some("1.0.0"), "Stream"));
        assert!(have.is_found("video ada") && have.is_found("") && !have.is_found("obs light"));
        assert_eq!([short("1.0.0.0"), short("1.0.0"), short("1.0"), short("1.0.0.5")], ["1.0.0", "1.0.0", "1.0", "1.0.0.5"]);
    }

    #[test]
    fn what_the_registry_recommends_is_first() {
        let tagged = |id: &str, featured: bool, tags: &[&str]| offer(id, "1.0.0", json!({ "featured": featured, "tags": tags }));
        let offers = [tagged("a", false, &["Light"]), tagged("b", true, &["Music", "Light"]), offer("c", "1.0.0", json!({ "platforms": [], "tags": ["Music"] }))];
        assert_eq!(offered(&offers).iter().map(|offer| &*offer.id).collect::<Vec<_>>(), ["b", "a"]);
        assert_eq!(kinds(&offers), ["Light"], "there is more than one of");
    }
}
