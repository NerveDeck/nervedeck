//! Icons, as saved values name them: a Lucide icon (`mic`) or a picture the engine has (`imports/logo.png`).

use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::Arc;

use base64::Engine as _;
use gpui_kit::component::{ActiveTheme as _, Icon};
use gpui_kit::*;
use nervedeck_api::{IconImage, Request};
use nervedeck_icons::lucide;

use crate::engine::ask;

/// The component kit's own icons, and Lucide's as `lucide/<name>.svg`.
pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        match path.strip_prefix("lucide/").and_then(|file| file.strip_suffix(".svg")) {
            Some(name) => Ok(lucide::svg(name).map(|svg| Cow::Borrowed(svg.as_bytes()))),
            None => assets::Assets.load(path),
        }
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        assets::Assets.list(path)
    }
}

/// By value and by whether it is for a dark window. `None`: on its way, or there is none.
#[derive(Default)]
struct Pictures(HashMap<(String, bool), Option<Arc<Image>>>);

impl Global for Pictures {}

/// In the colour of the text around it, or as it is when it's a picture. Without a value, or when it can't be
/// drawn, `instead`.
pub fn icon(value: Option<&str>, instead: &str, size: Pixels, cx: &mut App) -> AnyElement {
    match value {
        Some(value) if lucide::svg(value).is_none() => {
            let dark = cx.theme().mode.is_dark();
            let picture = picture((value.to_owned(), dark), |cx| Request::GetIconImage { icon: value.to_owned(), ink: Some(ink(cx)) }, cx);
            drawn(picture, instead, size)
        }
        other => drawn(None, other.unwrap_or(instead), size),
    }
}

/// Of a plugin in the registry, the same in dark and light.
pub fn of_registry(uuid: &str, instead: &str, size: Pixels, cx: &mut App) -> AnyElement {
    let picture = picture((format!("{REGISTRY}{uuid}"), false), |_| Request::GetRegistryIcon { uuid: uuid.to_owned() }, cx);
    drawn(picture, instead, size)
}

/// No icon's value begins like this.
const REGISTRY: &str = "registry:";

/// Icons of the registry that couldn't be read are asked for again.
pub fn try_again(cx: &mut App) {
    cx.default_global::<Pictures>().0.retain(|(value, _), image| image.is_some() || !value.starts_with(REGISTRY));
}

/// The picture, or else the Lucide icon with this name.
fn drawn(picture: Option<Arc<Image>>, name: &str, size: Pixels) -> AnyElement {
    match picture {
        Some(picture) => img(picture).size(size).flex_shrink_0().into_any_element(),
        None => Icon::empty().path(format!("lucide/{name}.svg")).size(size).flex_shrink_0().into_any_element(),
    }
}

/// What the engine has for it; asked for once, and drawn when it's here.
fn picture(key: (String, bool), request: impl FnOnce(&App) -> Request, cx: &mut App) -> Option<Arc<Image>> {
    if let Some(known) = cx.default_global::<Pictures>().0.get(&key) {
        return known.clone();
    }
    cx.default_global::<Pictures>().0.insert(key.clone(), None);
    let answer = ask::<IconImage>(request(cx), cx);
    cx.spawn(async move |cx| match answer.await.and_then(|image| decode(&image)) {
        Ok(image) => cx.update(|cx| {
            cx.default_global::<Pictures>().0.insert(key, Some(Arc::new(image)));
            cx.refresh_windows();
        }),
        Err(e) => log::warn!("The icon {} can't be shown: {e}", key.0),
    })
    .detach();
    None
}

/// The files whose names begin with `folder` came or went: they are asked for again.
pub fn forget(folder: &str, cx: &mut App) {
    let known = &mut cx.default_global::<Pictures>().0;
    let gone: Vec<_> = known.extract_if(|(value, _), _| value.starts_with(folder)).filter_map(|(_, image)| image).collect();
    gone.into_iter().for_each(|image| image.remove_asset(cx));
    cx.refresh_windows();
}

/// The colour Lucide icons are drawn in, `#rrggbb`: that of the text.
pub fn ink(cx: &App) -> String {
    let ink = Rgba::from(cx.theme().foreground);
    let [r, g, b] = [ink.r, ink.g, ink.b].map(|c| (c * 255.).round() as u8);
    format!("#{r:02x}{g:02x}{b:02x}")
}

/// A picture as `data:image/jpeg;base64,…`.
pub fn from_data_url(url: &str) -> Result<Image, String> {
    let (mime, base64) = url.strip_prefix("data:").and_then(|url| url.split_once(";base64,")).ok_or("it is no picture")?;
    decode(&IconImage { mime: mime.to_owned(), base64: base64.to_owned(), forever: true })
}

pub fn decode(image: &IconImage) -> Result<Image, String> {
    let format = match image.mime.as_str() {
        "image/x-icon" => ImageFormat::Ico,
        mime => ImageFormat::from_mime_type(mime).ok_or_else(|| format!("{mime} is no picture"))?,
    };
    let bytes = base64::engine::general_purpose::STANDARD.decode(&image.base64).map_err(|e| e.to_string())?;
    Ok(Image::from_bytes(format, bytes))
}
