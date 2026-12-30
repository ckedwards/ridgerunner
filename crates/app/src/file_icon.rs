//! A file's icon, by its type: the language's or format's logo, as VS Code
//! draws them, from Material Icon Theme (`assets/file-icons/`, MIT). They
//! keep their own colors, so they're drawn as pictures, not tinted as the
//! app's other icons are. A file of a type with none of its own has Lucide's
//! outline file, in the color it's given.

use gpui::{AnyElement, Hsla, Image, ImageFormat, IntoElement, Pixels, Styled, img, svg};
use std::collections::HashMap;
use std::sync::{Arc, OnceLock};

/// Each icon by name, with its SVG.
macro_rules! icons {
    ($($name:literal),* $(,)?) => {
        &[$(($name, include_bytes!(concat!("../assets/file-icons/", $name, ".svg")))),*]
    };
}

const ICONS: &[(&str, &[u8])] = icons!(
    "audio",
    "c",
    "certificate",
    "changelog",
    "clojure",
    "cmake",
    "console",
    "cpp",
    "csharp",
    "css",
    "dart",
    "database",
    "diff",
    "docker",
    "document",
    "elixir",
    "erlang",
    "font",
    "git",
    "go",
    "gradle",
    "graphql",
    "h",
    "haskell",
    "hpp",
    "html",
    "image",
    "java",
    "javascript",
    "json",
    "julia",
    "jupyter",
    "kotlin",
    "less",
    "lock",
    "log",
    "lua",
    "makefile",
    "markdown",
    "nix",
    "nodejs",
    "ocaml",
    "pdf",
    "perl",
    "php",
    "powershell",
    "proto",
    "python",
    "r",
    "react",
    "react_ts",
    "readme",
    "ruby",
    "rust",
    "sass",
    "scala",
    "settings",
    "svelte",
    "svg",
    "swift",
    "table",
    "terraform",
    "toml",
    "tune",
    "typescript",
    "video",
    "vim",
    "vue",
    "xml",
    "yaml",
    "zig",
    "zip",
);

/// Whole names, matched without case, before the extension.
const NAMES: &[(&str, &str)] = &[
    ("dockerfile", "docker"),
    ("containerfile", "docker"),
    ("docker-compose.yml", "docker"),
    ("docker-compose.yaml", "docker"),
    ("compose.yml", "docker"),
    ("compose.yaml", "docker"),
    ("makefile", "makefile"),
    ("gnumakefile", "makefile"),
    ("cmakelists.txt", "cmake"),
    (".gitignore", "git"),
    (".gitattributes", "git"),
    (".gitmodules", "git"),
    (".gitkeep", "git"),
    ("package.json", "nodejs"),
    ("package-lock.json", "lock"),
    ("cargo.lock", "lock"),
    ("yarn.lock", "lock"),
    ("pnpm-lock.yaml", "lock"),
    ("poetry.lock", "lock"),
    ("uv.lock", "lock"),
    ("flake.lock", "lock"),
    ("gemfile.lock", "lock"),
    ("go.sum", "lock"),
    ("gemfile", "ruby"),
    ("rakefile", "ruby"),
    ("go.mod", "go"),
    (".env", "tune"),
    (".editorconfig", "settings"),
];

/// Names that start so, before a dot or at the end: `README.md`,
/// `LICENSE-MIT`, `.env.local`.
const STARTS: &[(&str, &str)] = &[
    ("readme", "readme"),
    ("license", "certificate"),
    ("licence", "certificate"),
    ("copying", "certificate"),
    ("changelog", "changelog"),
    (".env.", "tune"),
    ("dockerfile.", "docker"),
];

/// Extensions, matched without case.
const EXTENSIONS: &[(&str, &str)] = &[
    ("rs", "rust"),
    ("ron", "rust"),
    ("py", "python"),
    ("pyi", "python"),
    ("pyw", "python"),
    ("js", "javascript"),
    ("mjs", "javascript"),
    ("cjs", "javascript"),
    ("ts", "typescript"),
    ("mts", "typescript"),
    ("cts", "typescript"),
    ("jsx", "react"),
    ("tsx", "react_ts"),
    ("json", "json"),
    ("jsonc", "json"),
    ("json5", "json"),
    ("toml", "toml"),
    ("yml", "yaml"),
    ("yaml", "yaml"),
    ("md", "markdown"),
    ("markdown", "markdown"),
    ("mdx", "markdown"),
    ("html", "html"),
    ("htm", "html"),
    ("xhtml", "html"),
    ("css", "css"),
    ("scss", "sass"),
    ("sass", "sass"),
    ("less", "less"),
    ("go", "go"),
    ("java", "java"),
    ("jar", "java"),
    ("kt", "kotlin"),
    ("kts", "kotlin"),
    ("c", "c"),
    ("cc", "cpp"),
    ("cpp", "cpp"),
    ("cxx", "cpp"),
    ("h", "h"),
    ("hh", "hpp"),
    ("hpp", "hpp"),
    ("hxx", "hpp"),
    ("cs", "csharp"),
    ("rb", "ruby"),
    ("erb", "ruby"),
    ("php", "php"),
    ("swift", "swift"),
    ("sh", "console"),
    ("bash", "console"),
    ("zsh", "console"),
    ("fish", "console"),
    ("ksh", "console"),
    ("bat", "console"),
    ("cmd", "console"),
    ("ps1", "powershell"),
    ("psm1", "powershell"),
    ("lua", "lua"),
    ("zig", "zig"),
    ("zon", "zig"),
    ("sql", "database"),
    ("sqlite", "database"),
    ("db", "database"),
    ("dockerfile", "docker"),
    ("lock", "lock"),
    ("png", "image"),
    ("jpg", "image"),
    ("jpeg", "image"),
    ("gif", "image"),
    ("webp", "image"),
    ("bmp", "image"),
    ("ico", "image"),
    ("tif", "image"),
    ("tiff", "image"),
    ("avif", "image"),
    ("svg", "svg"),
    ("pdf", "pdf"),
    ("xml", "xml"),
    ("xsd", "xml"),
    ("plist", "xml"),
    ("nix", "nix"),
    ("mk", "makefile"),
    ("cmake", "cmake"),
    ("ini", "settings"),
    ("cfg", "settings"),
    ("conf", "settings"),
    ("properties", "settings"),
    ("env", "tune"),
    ("txt", "document"),
    ("log", "log"),
    ("vue", "vue"),
    ("svelte", "svelte"),
    ("hs", "haskell"),
    ("lhs", "haskell"),
    ("ex", "elixir"),
    ("exs", "elixir"),
    ("heex", "elixir"),
    ("erl", "erlang"),
    ("hrl", "erlang"),
    ("dart", "dart"),
    ("tf", "terraform"),
    ("tfvars", "terraform"),
    ("hcl", "terraform"),
    ("graphql", "graphql"),
    ("gql", "graphql"),
    ("proto", "proto"),
    ("csv", "table"),
    ("tsv", "table"),
    ("mp4", "video"),
    ("mov", "video"),
    ("webm", "video"),
    ("mkv", "video"),
    ("mp3", "audio"),
    ("wav", "audio"),
    ("flac", "audio"),
    ("ogg", "audio"),
    ("m4a", "audio"),
    ("zip", "zip"),
    ("tar", "zip"),
    ("gz", "zip"),
    ("tgz", "zip"),
    ("bz2", "zip"),
    ("xz", "zip"),
    ("7z", "zip"),
    ("zst", "zip"),
    ("ttf", "font"),
    ("otf", "font"),
    ("woff", "font"),
    ("woff2", "font"),
    ("scala", "scala"),
    ("sc", "scala"),
    ("r", "r"),
    ("rmd", "r"),
    ("pl", "perl"),
    ("pm", "perl"),
    ("ipynb", "jupyter"),
    ("diff", "diff"),
    ("patch", "diff"),
    ("ml", "ocaml"),
    ("mli", "ocaml"),
    ("jl", "julia"),
    ("clj", "clojure"),
    ("cljs", "clojure"),
    ("cljc", "clojure"),
    ("edn", "clojure"),
    ("gradle", "gradle"),
    ("vim", "vim"),
    ("pem", "certificate"),
    ("crt", "certificate"),
];

/// The icon's name for a file, by its path or name; `None` for a type with
/// none of its own.
pub fn icon_name(path: &str) -> Option<&'static str> {
    let name = path.rsplit(['/', '\\']).next()?.to_lowercase();
    let find = |table: &[(&str, &'static str)], key: &str| {
        table.iter().find(|(k, _)| *k == key).map(|(_, icon)| *icon)
    };
    if let Some(icon) = find(NAMES, &name) {
        return Some(icon);
    }
    let starts = STARTS.iter().find(|(start, _)| {
        name.strip_prefix(start).is_some_and(|rest| {
            start.ends_with('.') || rest.is_empty() || rest.starts_with(['.', '-', '_'])
        })
    });
    if let Some((_, icon)) = starts {
        return Some(icon);
    }
    // The last extension: `a.test.ts` is TypeScript. A dot that starts the
    // name isn't one: `.bashrc` has none.
    let (stem, ext) = name.rsplit_once('.')?;
    (!stem.is_empty()).then(|| find(EXTENSIONS, ext)).flatten()
}

/// The picture of a file's icon, made once for each icon.
pub fn picture(path: &str) -> Option<Arc<Image>> {
    static PICTURES: OnceLock<HashMap<&'static str, Arc<Image>>> = OnceLock::new();
    let pictures = PICTURES.get_or_init(|| {
        (ICONS.iter())
            .map(|(name, svg)| {
                (
                    *name,
                    Arc::new(Image::from_bytes(ImageFormat::Svg, svg.to_vec())),
                )
            })
            .collect()
    });
    pictures.get(icon_name(path)?).cloned()
}

/// A file's icon at `size`, or the outline file in `color` for a type with
/// none of its own.
pub fn view(path: &str, size: Pixels, color: Hsla) -> AnyElement {
    match picture(path) {
        Some(picture) => img(picture).size(size).flex_none().into_any_element(),
        None => (svg().path("icons/file.svg").size(size).flex_none())
            .text_color(color)
            .into_any_element(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_known_by_its_name_then_its_extension() {
        for (path, icon) in [
            ("crates/app/src/main.rs", Some("rust")),
            ("shop/cart.py", Some("python")),
            ("web/a.test.ts", Some("typescript")),
            ("Component.TSX", Some("react_ts")),
            ("Cargo.lock", Some("lock")),
            ("Cargo.toml", Some("toml")),
            ("Makefile", Some("makefile")),
            ("Dockerfile", Some("docker")),
            ("Dockerfile.dev", Some("docker")),
            ("README.md", Some("readme")),
            ("LICENSE-MIT", Some("certificate")),
            ("licenses.md", Some("markdown")),
            (".env", Some("tune")),
            (".env.local", Some("tune")),
            (".gitignore", Some("git")),
            ("notes.txt", Some("document")),
            (".bashrc", None),
            ("data.xyz", None),
            ("bin/ridged", None),
        ] {
            assert_eq!(icon_name(path), icon, "{path}");
        }
    }

    #[test]
    fn every_icon_named_is_one_there_is_and_every_one_is_named() {
        let named: std::collections::HashSet<&str> = (NAMES.iter())
            .chain(STARTS)
            .chain(EXTENSIONS)
            .map(|(_, icon)| *icon)
            .collect();
        let there: std::collections::HashSet<&str> = ICONS.iter().map(|(n, _)| *n).collect();
        assert_eq!(named, there);
        for (name, svg) in ICONS {
            assert!(svg.starts_with(b"<svg"), "{name} isn't an SVG");
        }
    }
}
