//! The "symbols" icon set: plain Unicode (no Nerd Font needed). Folders get a
//! closed/open glyph; files get a glyph by kind, colored by language or
//! type; anything unknown gets a generic dim glyph.
//!
//! Every glyph is one column wide and has no emoji presentation, so the
//! tree stays aligned in any terminal and font.

use ratatui::style::Color;

use crate::theme::Theme;

pub const FOLDER_CLOSED: &str = "■";
pub const FOLDER_OPEN: &str = "□";
pub const UNKNOWN: &str = "◇";

/// An icon's color: a fixed language color, or a theme token.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tint {
    Rgb(u8, u8, u8),
    Dim,
    Text,
}

impl Tint {
    pub fn color(self, t: &Theme, truecolor: bool) -> Color {
        match self {
            Tint::Rgb(r, g, b) => crate::theme::rgb_color([r, g, b], truecolor),
            Tint::Dim => t.dim,
            Tint::Text => t.text,
        }
    }
}

/// A file icon: glyph and tint.
pub type Icon = (&'static str, Tint);

const fn rgb(hex: u32) -> Tint {
    Tint::Rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

// Glyphs by kind.
const CODE: &str = "◆";
const SHELL: &str = "❯";
const STYLE: &str = "#";
const JSON: &str = "{";
const MARKUP: &str = "‹";
const CONFIG: &str = "⚙";
const DOC: &str = "≡";
const PAPER: &str = "¶";
const IMAGE: &str = "◩";
const AUDIO: &str = "♪";
const VIDEO: &str = "▶";
const ARCHIVE: &str = "▣";
const TABLE: &str = "▦";
const DATA: &str = "▤";
const FONT: &str = "ᴀ";
const BINARY: &str = "▪";
const LOCK: &str = "◌";
const GIT: &str = "±";
const DOCKER: &str = "≋";
const LICENSE: &str = "§";
const TEST: &str = "✓";
const ENV: &str = "$";
const KEY: &str = "¤";

/// Icons for exact file names (lowercased).
fn by_name(name: &str) -> Option<Icon> {
    Some(match name {
        "dockerfile"
        | "containerfile"
        | ".dockerignore"
        | "docker-compose.yml"
        | "docker-compose.yaml"
        | "compose.yml"
        | "compose.yaml" => (DOCKER, rgb(0x2496ed)),
        "makefile" | "gnumakefile" | "justfile" | "rakefile" | "cmakelists.txt" | "meson.build"
        | "build.ninja" | "build" | "build.bazel" | "workspace" | "sconstruct" => {
            (CONFIG, rgb(0x6d8086))
        }
        ".gitignore"
        | ".gitattributes"
        | ".gitmodules"
        | ".gitkeep"
        | ".git-blame-ignore-revs"
        | ".mailmap" => (GIT, rgb(0xf14c28)),
        "license" | "license.md" | "license.txt" | "licence" | "copying" | "unlicense"
        | "notice" => (LICENSE, rgb(0xd0bf41)),
        "readme" | "readme.md" | "readme.txt" | "readme.rst" => (DOC, rgb(0x519aba)),
        "changelog" | "changelog.md" | "history.md" | "news" | "authors" | "contributors"
        | "contributing.md" | "code_of_conduct.md" | "security.md" => (DOC, rgb(0x8bc34a)),
        "cargo.toml" => (CONFIG, rgb(0xdea584)),
        "go.mod" | "go.work" => (CONFIG, rgb(0x00add8)),
        "package.json" | "tsconfig.json" | "jsconfig.json" | "deno.json" => (JSON, rgb(0xcbcb41)),
        "pyproject.toml" | "setup.py" | "setup.cfg" | "requirements.txt" | "pipfile"
        | "tox.ini" => (CONFIG, rgb(0x3572a5)),
        "gemfile" | "procfile" | "brewfile" | "vagrantfile" => (CONFIG, rgb(0xcc342d)),
        "cargo.lock" | "go.sum" | "package-lock.json" | "yarn.lock" | "pnpm-lock.yaml"
        | "bun.lock" | "bun.lockb" | "poetry.lock" | "pipfile.lock" | "gemfile.lock"
        | "composer.lock" | "flake.lock" | "uv.lock" | "mix.lock" => (LOCK, Tint::Dim),
        ".env" | ".envrc" => (ENV, rgb(0xfaf743)),
        ".editorconfig" | ".prettierrc" | ".eslintrc" | ".npmrc" | ".nvmrc" | ".babelrc"
        | ".clang-format" | ".clang-tidy" | ".rustfmt.toml" | "rustfmt.toml" | "clippy.toml"
        | ".prettierignore" | ".eslintignore" | ".stylelintrc" => (CONFIG, rgb(0x6d8086)),
        ".bashrc" | ".zshrc" | ".profile" | ".bash_profile" | ".zprofile" | ".inputrc" => {
            (SHELL, rgb(0x89e051))
        }
        "id_rsa" | "id_ed25519" | "id_ecdsa" | "known_hosts" | "authorized_keys" => {
            (KEY, rgb(0xe5c07b))
        }
        _ => return None,
    })
}

/// Test files, by naming convention.
fn is_test(name: &str) -> bool {
    let stem_ends = ["_test.go", "_test.rs", "_spec.rb", "_test.py", "_test.exs"];
    let infixes = [".test.", ".spec.", "_test.", "-test."];
    name.starts_with("test_") && name.ends_with(".py")
        || stem_ends.iter().any(|s| name.ends_with(s))
        || infixes.iter().any(|s| name.contains(s))
}

/// Icons for extensions (lowercased, without the dot).
fn by_ext(ext: &str) -> Option<Icon> {
    Some(match ext {
        // Systems and compiled languages
        "rs" => (CODE, rgb(0xdea584)),
        "go" => (CODE, rgb(0x00add8)),
        "c" => (CODE, rgb(0x599eff)),
        "h" => (CODE, rgb(0xa074c4)),
        "cpp" | "cc" | "cxx" | "c++" | "hpp" | "hh" | "hxx" | "ipp" | "inl" => {
            (CODE, rgb(0xf34b7d))
        }
        "zig" => (CODE, rgb(0xf69a1b)),
        "nim" => (CODE, rgb(0xffc200)),
        "d" => (CODE, rgb(0xba595e)),
        "v" | "sv" | "svh" | "vhd" | "vhdl" => (CODE, rgb(0x019833)),
        "asm" | "s" | "nasm" => (CODE, rgb(0x6e4c13)),
        "java" => (CODE, rgb(0xcc3e44)),
        "kt" | "kts" => (CODE, rgb(0x7f52ff)),
        "scala" | "sc" | "sbt" => (CODE, rgb(0xcc3e44)),
        "groovy" | "gradle" => (CODE, rgb(0x4298b8)),
        "clj" | "cljs" | "cljc" | "edn" => (CODE, rgb(0x8dc149)),
        "swift" => (CODE, rgb(0xf05138)),
        "m" | "mm" => (CODE, rgb(0x599eff)),
        "cs" | "csx" => (CODE, rgb(0x68217a)),
        "fs" | "fsx" | "fsi" => (CODE, rgb(0x378bba)),
        "vb" => (CODE, rgb(0x945db7)),
        "dart" => (CODE, rgb(0x03589c)),
        "hs" | "lhs" => (CODE, rgb(0xa074c4)),
        "ml" | "mli" => (CODE, rgb(0xe37933)),
        "elm" => (CODE, rgb(0x60b5cc)),
        "ex" | "exs" | "heex" | "eex" => (CODE, rgb(0xa074c4)),
        "erl" | "hrl" => (CODE, rgb(0xb83998)),
        "gleam" => (CODE, rgb(0xffaff3)),
        "cr" => (CODE, rgb(0xc8c8c8)),
        "jl" => (CODE, rgb(0xa270ba)),
        "r" | "rmd" => (CODE, rgb(0x2266ba)),
        "f" | "f90" | "f95" | "for" => (CODE, rgb(0x734f96)),
        "pas" | "pp" => (CODE, rgb(0xe3f171)),
        "lisp" | "el" | "scm" | "rkt" | "lsp" => (CODE, rgb(0x3fb68b)),
        "sol" => (CODE, rgb(0x519aba)),
        "wasm" | "wat" => (BINARY, rgb(0x5c4cdb)),
        // Scripting
        "py" | "pyi" | "pyw" | "pyx" | "ipynb" => (CODE, rgb(0x3572a5)),
        "rb" | "erb" | "rake" | "gemspec" => (CODE, rgb(0xcc342d)),
        "js" | "mjs" | "cjs" => (CODE, rgb(0xf1e05a)),
        "ts" | "mts" | "cts" => (CODE, rgb(0x3178c6)),
        "jsx" | "tsx" => (CODE, rgb(0x61dafb)),
        "vue" => (CODE, rgb(0x42b883)),
        "svelte" => (CODE, rgb(0xff3e00)),
        "astro" => (CODE, rgb(0xff5d01)),
        "php" | "phtml" => (CODE, rgb(0x777bb3)),
        "lua" | "luau" => (CODE, rgb(0x51a0cf)),
        "pl" | "pm" | "t" => (CODE, rgb(0x519aba)),
        "tcl" => (CODE, rgb(0xe4cc98)),
        "coffee" => (CODE, rgb(0xcbcb41)),
        "awk" | "sed" => (SHELL, rgb(0x89e051)),
        "sh" | "bash" | "zsh" | "fish" | "ksh" | "csh" | "tcsh" | "command" => {
            (SHELL, rgb(0x89e051))
        }
        "ps1" | "psm1" | "psd1" => (SHELL, rgb(0x4273ca)),
        "bat" | "cmd" => (SHELL, rgb(0xc1f12e)),
        "vim" => (CODE, rgb(0x019833)),
        "nix" => (CODE, rgb(0x7ebae4)),
        // Web
        "html" | "htm" | "xhtml" => (MARKUP, rgb(0xe44d26)),
        "css" => (STYLE, rgb(0x42a5f5)),
        "scss" | "sass" => (STYLE, rgb(0xc6538c)),
        "less" => (STYLE, rgb(0x563d7c)),
        "styl" => (STYLE, rgb(0x8dc149)),
        "hbs" | "handlebars" | "mustache" | "njk" | "jinja" | "j2" | "liquid" | "ejs" | "pug"
        | "haml" | "slim" | "twig" => (MARKUP, rgb(0xe37933)),
        "graphql" | "gql" => (CODE, rgb(0xe535ab)),
        // Data and config
        "json" | "jsonc" | "json5" | "geojson" | "webmanifest" => (JSON, rgb(0xcbcb41)),
        "ndjson" | "jsonl" => (JSON, rgb(0xcbcb41)),
        "yaml" | "yml" => (CONFIG, rgb(0xcb171e)),
        "toml" => (CONFIG, rgb(0x9c4221)),
        "ini" | "cfg" | "conf" | "config" | "properties" | "prefs" | "desktop" | "service"
        | "timer" | "socket" | "mount" => (CONFIG, rgb(0x6d8086)),
        "env" => (ENV, rgb(0xfaf743)),
        "xml" | "xsd" | "xsl" | "xslt" | "plist" | "csproj" | "fsproj" | "vbproj" | "sln"
        | "props" | "targets" | "resx" | "xaml" | "storyboard" | "xib" => (MARKUP, rgb(0xe37933)),
        "proto" => (CODE, rgb(0xc0c0c0)),
        "thrift" | "avsc" | "capnp" => (CODE, rgb(0xc0c0c0)),
        "tf" | "tfvars" | "hcl" => (CONFIG, rgb(0x5f43e9)),
        "cue" | "dhall" | "jsonnet" | "libsonnet" | "nickel" | "ncl" | "kdl" | "ron" => {
            (CONFIG, rgb(0x6d8086))
        }
        "csv" | "tsv" | "psv" => (TABLE, rgb(0x89e051)),
        "xls" | "xlsx" | "ods" | "numbers" => (TABLE, rgb(0x207245)),
        "sql" | "psql" | "mysql" | "pgsql" | "prql" => (DATA, rgb(0xdad8d8)),
        "db" | "sqlite" | "sqlite3" | "mdb" | "accdb" | "parquet" | "avro" | "arrow"
        | "feather" | "orc" | "duckdb" | "rdb" | "h5" | "hdf5" => (DATA, rgb(0xdad8d8)),
        "lock" => (LOCK, Tint::Dim),
        // Docs
        "md" | "markdown" | "mdx" | "mkd" => (DOC, rgb(0x519aba)),
        "txt" | "text" | "log" | "out" => (DOC, Tint::Text),
        "rst" | "adoc" | "asciidoc" | "org" | "textile" | "wiki" | "pod" | "rdoc" => {
            (DOC, rgb(0x519aba))
        }
        "tex" | "latex" | "sty" | "cls" | "bib" | "bst" => (DOC, rgb(0x3d6117)),
        "typ" => (DOC, rgb(0x239dad)),
        "man" | "1" | "2" | "3" | "5" | "7" | "8" => (DOC, Tint::Text),
        "pdf" => (PAPER, rgb(0xb30b00)),
        "doc" | "docx" | "odt" | "rtf" | "pages" => (PAPER, rgb(0x185abd)),
        "ppt" | "pptx" | "odp" | "key" => (PAPER, rgb(0xcb4a32)),
        "epub" | "mobi" | "djvu" => (PAPER, rgb(0x8bc34a)),
        // Media
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "ico" | "icns" | "tif" | "tiff"
        | "avif" | "heic" | "heif" | "jxl" | "raw" | "cr2" | "nef" | "psd" | "xcf" | "kra"
        | "ai" | "eps" | "tga" | "dds" | "exr" | "hdr" | "qoi" | "pbm" | "pgm" | "ppm" => {
            (IMAGE, rgb(0xa074c4))
        }
        "svg" => (IMAGE, rgb(0xffb13b)),
        "blend" | "fbx" | "obj" | "stl" | "gltf" | "glb" | "3ds" | "dae" | "ply" | "usd"
        | "usdz" => (IMAGE, rgb(0xea7600)),
        "mp3" | "wav" | "flac" | "ogg" | "oga" | "opus" | "m4a" | "aac" | "aiff" | "aif"
        | "wma" | "mid" | "midi" | "alac" => (AUDIO, rgb(0xe8274b)),
        "mp4" | "mkv" | "webm" | "mov" | "avi" | "wmv" | "flv" | "m4v" | "mpg" | "mpeg" | "3gp"
        | "ogv" => (VIDEO, rgb(0xfd971f)),
        "ttf" | "otf" | "woff" | "woff2" | "eot" | "fon" | "fnt" | "bdf" | "pcf" => {
            (FONT, Tint::Text)
        }
        // Archives and packages
        "zip" | "tar" | "gz" | "tgz" | "bz2" | "tbz" | "tbz2" | "xz" | "txz" | "zst" | "lz"
        | "lzma" | "lz4" | "7z" | "rar" | "cab" | "z" | "deb" | "rpm" | "apk" | "aab" | "jar"
        | "war" | "ear" | "nupkg" | "whl" | "egg" | "gem" | "crate" | "dmg" | "iso" | "img"
        | "pkg" | "msi" | "appimage" | "flatpak" | "snap" | "vsix" => (ARCHIVE, rgb(0xeca517)),
        // Binaries and objects
        "exe" | "dll" | "so" | "dylib" | "a" | "lib" | "o" | "ko" | "elf" | "bin" | "class"
        | "pyc" | "pyo" | "pdb" | "rlib" | "rmeta" => (BINARY, Tint::Dim),
        // Security
        "pem" | "crt" | "cer" | "der" | "pub" | "p12" | "pfx" | "csr" | "gpg" | "asc" | "sig"
        | "jks" | "keystore" => (KEY, rgb(0xe5c07b)),
        // Patches and diffs
        "diff" | "patch" | "rej" | "orig" => (GIT, rgb(0x41535b)),
        _ => return None,
    })
}

/// The icon for a file name.
pub fn file_icon(name: &str) -> Icon {
    let lower = name.to_lowercase();
    if let Some(i) = by_name(&lower) {
        return i;
    }
    if lower.starts_with(".env.") {
        return (ENV, rgb(0xfaf743));
    }
    if lower.starts_with("license") || lower.starts_with("licence") {
        return (LICENSE, rgb(0xd0bf41));
    }
    if lower.starts_with("readme") {
        return (DOC, rgb(0x519aba));
    }
    if lower.starts_with("dockerfile") || lower.ends_with(".dockerfile") {
        return (DOCKER, rgb(0x2496ed));
    }
    if is_test(&lower) {
        return (TEST, rgb(0x8bc34a));
    }
    if lower.ends_with(".d.ts") {
        return (CODE, rgb(0x3178c6));
    }
    for compound in [".tar.gz", ".tar.xz", ".tar.bz2", ".tar.zst"] {
        if lower.ends_with(compound) {
            return (ARCHIVE, rgb(0xeca517));
        }
    }
    match lower.rsplit_once('.') {
        Some((stem, e)) if !stem.is_empty() => by_ext(e).unwrap_or((UNKNOWN, Tint::Dim)),
        _ => (UNKNOWN, Tint::Dim),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use unicode_width::UnicodeWidthStr;

    #[test]
    fn every_glyph_is_one_column_and_not_emoji() {
        let glyphs = [
            FOLDER_CLOSED,
            FOLDER_OPEN,
            UNKNOWN,
            CODE,
            SHELL,
            STYLE,
            JSON,
            MARKUP,
            CONFIG,
            DOC,
            PAPER,
            IMAGE,
            AUDIO,
            VIDEO,
            ARCHIVE,
            TABLE,
            DATA,
            FONT,
            BINARY,
            LOCK,
            GIT,
            DOCKER,
            LICENSE,
            TEST,
            ENV,
            KEY,
        ];
        for g in glyphs {
            assert_eq!(g.width(), 1, "{g:?}");
            assert_eq!(g.chars().count(), 1, "{g:?}");
            // no variation selectors (which could switch to emoji presentation)
            assert!(!g.contains('\u{fe0f}'));
        }
    }

    #[test]
    fn names_tests_and_extensions() {
        assert_eq!(file_icon("main.go").0, CODE);
        assert_eq!(file_icon("main.go").1, rgb(0x00add8));
        assert_eq!(file_icon("lib.rs").1, rgb(0xdea584));
        assert_eq!(file_icon("tree_test.go").0, TEST);
        assert_eq!(file_icon("app.spec.ts").0, TEST);
        assert_eq!(file_icon("test_api.py").0, TEST);
        assert_eq!(file_icon("Dockerfile").0, DOCKER);
        assert_eq!(file_icon("Dockerfile.dev").0, DOCKER);
        assert_eq!(file_icon("Makefile").0, CONFIG);
        assert_eq!(file_icon("Cargo.toml").1, rgb(0xdea584));
        assert_eq!(file_icon("Cargo.lock").0, LOCK);
        assert_eq!(file_icon(".gitignore").0, GIT);
        assert_eq!(file_icon("LICENSE").0, LICENSE);
        assert_eq!(file_icon("LICENSE-APACHE").0, LICENSE);
        assert_eq!(file_icon("README.md").0, DOC);
        assert_eq!(file_icon(".env.local").0, ENV);
        assert_eq!(file_icon("types.d.ts").1, rgb(0x3178c6));
        assert_eq!(file_icon("release.tar.gz").0, ARCHIVE);
        assert_eq!(file_icon("logo.PNG").0, IMAGE);
        assert_eq!(file_icon("song.flac").0, AUDIO);
        assert_eq!(file_icon("clip.mkv").0, VIDEO);
        assert_eq!(file_icon("data.csv").0, TABLE);
        assert_eq!(file_icon("schema.sql").0, DATA);
        assert_eq!(file_icon("install.sh").0, SHELL);
        assert_eq!(file_icon("styles.scss").0, STYLE);
        assert_eq!(file_icon("index.html").0, MARKUP);
        assert_eq!(file_icon("config.yaml").0, CONFIG);
        assert_eq!(file_icon("package.json").0, JSON);
        assert_eq!(file_icon("cert.pem").0, KEY);
        // unknowns: no extension, an unknown extension, a bare dotfile
        assert_eq!(file_icon("weird.xyz"), (UNKNOWN, Tint::Dim));
        assert_eq!(file_icon("NOTES"), (UNKNOWN, Tint::Dim));
        assert_eq!(file_icon(".somerc"), (UNKNOWN, Tint::Dim));
    }

    #[test]
    fn coverage_is_wide() {
        let exts = [
            "rs", "go", "c", "cpp", "java", "kt", "swift", "cs", "py", "rb", "js", "ts", "tsx",
            "php", "lua", "sh", "ps1", "html", "css", "json", "yaml", "toml", "xml", "md", "txt",
            "pdf", "png", "svg", "mp3", "mp4", "ttf", "zip", "exe", "sql", "csv", "proto", "tf",
            "nix", "zig", "dart", "ex", "hs", "ml", "r", "jl", "vue", "svelte", "graphql", "lock",
        ];
        for e in exts {
            assert!(by_ext(e).is_some(), "{e}");
        }
    }
}
