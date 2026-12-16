use cosmic::widget::icon;
use std::{collections::HashMap, path::PathBuf, sync::LazyLock};

static ICONS: LazyLock<HashMap<&'static str, PathBuf>> = LazyLock::new(|| {
    let mut roots = Vec::new();
    if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
        roots.push(
            std::env::var_os("XDG_DATA_HOME")
                .map(PathBuf::from)
                .unwrap_or_else(|| home.join(".local/share"))
                .join("icons"),
        );
        roots.push(home.join(".icons"));
    }
    roots.extend([
        PathBuf::from("/usr/local/share/icons"),
        PathBuf::from("/usr/share/icons"),
    ]);
    include_str!("../data/papirus.txt")
        .lines()
        .filter_map(|line| {
            let mut words = line.split_whitespace();
            let kind = words.next()?;
            for name in words {
                for root in &roots {
                    let path = root.join(format!("Papirus/32x32/{name}.svg"));
                    if path.is_file() {
                        return Some((kind, path));
                    }
                }
            }
            None
        })
        .collect()
});

pub fn panel_icon(kind: &str, fallback: &str) -> icon::Handle {
    if let Some(path) = ICONS.get(kind) {
        return icon::from_path(path.clone());
    }
    icon::from_name(fallback.to_owned())
        .symbolic(fallback.ends_with("-symbolic"))
        .handle()
}
