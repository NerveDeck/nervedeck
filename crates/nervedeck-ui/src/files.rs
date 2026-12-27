//! The system's file dialogs. None: the user closed it without choosing.

use std::path::PathBuf;

use gpui_kit::{AsyncWindowContext, PathPromptOptions};

fn wrong(e: impl std::fmt::Display) -> String {
    format!("The file dialog can't be shown: {e}")
}

/// Have the user pick a file.
pub async fn open(cx: &mut AsyncWindowContext) -> Result<Option<PathBuf>, String> {
    pick(false, cx).await
}

async fn pick(folder: bool, cx: &mut AsyncWindowContext) -> Result<Option<PathBuf>, String> {
    let options = PathPromptOptions { files: !folder, directories: folder, multiple: false, prompt: None };
    let picked = cx.update(|_, cx| cx.prompt_for_paths(options)).map_err(wrong)?;
    Ok(picked.await.map_err(wrong)?.map_err(wrong)?.and_then(|mut paths| paths.pop()))
}

/// Have the user pick a folder.
pub async fn folder(cx: &mut AsyncWindowContext) -> Result<Option<PathBuf>, String> {
    pick(true, cx).await
}

/// Have the user say where to save a file, for which `name` is suggested.
pub async fn save(name: &str, cx: &mut AsyncWindowContext) -> Result<Option<PathBuf>, String> {
    let folder = dirs::document_dir().or_else(dirs::home_dir).unwrap_or_default();
    let picked = cx.update(|_, cx| cx.prompt_for_new_path(&folder, Some(name))).map_err(wrong)?;
    picked.await.map_err(wrong)?.map_err(wrong)
}
