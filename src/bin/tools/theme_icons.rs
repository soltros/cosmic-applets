use cosmic::widget::icon;
use freedesktop_desktop_entry::IconSource;
use std::{
    cell::RefCell,
    collections::HashMap,
    path::{Path, PathBuf},
};

// Keep the original panel artwork across sizes. The widget scales the
// resulting handle independently, including in the chooser and pin editor.
const SOURCE_SIZE: u16 = 24;

#[derive(Default)]
pub struct Icons {
    theme: String,
    roots: Vec<PathBuf>,
    handles: HashMap<String, Option<icon::Handle>>,
}

thread_local! {
    static ICONS: RefCell<Icons> = RefCell::default();
}

impl Icons {
    fn load(theme: String) -> Self {
        let mut bases: Vec<_> = dirs::data_dir()
            .map(|p| p.join("icons"))
            .into_iter()
            .collect();
        if let Some(home) = dirs::home_dir() {
            bases.push(home.join(".icons"));
        }
        let data = std::env::var_os("XDG_DATA_DIRS")
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "/usr/local/share:/usr/share".into());
        bases.extend(std::env::split_paths(&data).map(|p| p.join("icons")));
        let mut names = vec![theme.clone()];
        let mut roots = Vec::new();
        let mut i = 0;
        while i < names.len() {
            let name = names[i].clone();
            i += 1;
            if Path::new(&name)
                .file_name()
                .is_none_or(|part| part != name.as_str())
            {
                continue;
            }
            let paths: Vec<_> = bases.iter().map(|p| p.join(&name)).collect();
            if let Some(index) = paths
                .iter()
                .find_map(|p| std::fs::read_to_string(p.join("index.theme")).ok())
            {
                for line in index.lines() {
                    if let Some((key, value)) = line.split_once('=')
                        && key.trim() == "Inherits"
                    {
                        for parent in value.split([',', ';']).map(str::trim) {
                            if !parent.is_empty() && !names.iter().any(|n| n == parent) {
                                names.push(parent.into());
                            }
                        }
                    }
                }
            }
            roots.extend(paths);
        }
        Self {
            theme,
            roots,
            handles: HashMap::new(),
        }
    }

    fn resolve(&self, id: &str, source: Option<&IconSource>) -> Option<icon::Handle> {
        let primary = match source {
            Some(IconSource::Path(p)) => p.file_stem().and_then(|s| s.to_str()).unwrap_or(id),
            Some(IconSource::Name(name)) => name,
            None => id,
        };
        // libcosmic can also search unrelated themes or pixmaps. Accept only
        // paths inside the selected theme or its declared parents. Preserve
        // symlinks, since they are intentional overrides in overlay themes.
        let lookup = |name: &str| {
            if name.is_empty() || name.contains('/') {
                return None;
            }
            let path = icon::from_name(name.to_owned())
                .fallback(None)
                .size(SOURCE_SIZE)
                .prefer_svg(true)
                .path()?;
            let rank = self.roots.iter().position(|root| path.starts_with(root))?;
            Some((rank, path))
        };
        let lower = id.to_lowercase();
        let path = [primary, id, lower.as_str()]
            .into_iter()
            .filter_map(lookup)
            .min_by_key(|(rank, _)| *rank)
            .or_else(|| lookup("application-x-executable"))
            .or_else(|| lookup("applications-other"))?;
        Some(icon::from_path(path.1))
    }
}

pub fn application(id: &str, source: Option<&IconSource>) -> Option<icon::Handle> {
    ICONS.with_borrow_mut(|icons| {
        let theme = cosmic::icon_theme::default();
        if theme != icons.theme {
            *icons = Icons::load(theme);
        }
        if let Some(handle) = icons.handles.get(id) {
            return handle.clone();
        }
        let handle = icons.resolve(id, source);
        icons.handles.insert(id.to_owned(), handle.clone());
        handle
    })
}
