//! The "emoji" icon set (no Nerd Font needed). Folders get a closed or
//! open folder; files get an emoji by language or type; anything unknown
//! gets a plain page.
//!
//! Every icon is a single code point with default emoji presentation, so
//! terminals draw it two columns wide without needing a variation selector
//! (emoji like ⚙️ that need one are avoided: terminals disagree on their
//! width, which would misalign the tree).

pub const FOLDER_CLOSED: &str = "📁";
pub const FOLDER_OPEN: &str = "📂";
pub const UNKNOWN: &str = "📄";

/// Icons for exact file names (lowercased).
fn by_name(name: &str) -> Option<&'static str> {
    Some(match name {
        "dockerfile"
        | "containerfile"
        | ".dockerignore"
        | "docker-compose.yml"
        | "docker-compose.yaml"
        | "compose.yml"
        | "compose.yaml" => "🐳",
        "makefile" | "gnumakefile" | "justfile" | "rakefile" | "cmakelists.txt" | "meson.build"
        | "build.ninja" | "build" | "build.bazel" | "workspace" | "sconstruct" => "🔨",
        ".gitignore"
        | ".gitattributes"
        | ".gitmodules"
        | ".gitkeep"
        | ".git-blame-ignore-revs"
        | ".mailmap" => "🌿",
        "license" | "license.md" | "license.txt" | "licence" | "copying" | "unlicense"
        | "notice" => "📜",
        "readme" | "readme.md" | "readme.txt" | "readme.rst" => "📖",
        "changelog" | "changelog.md" | "history.md" | "news" => "📰",
        "authors" | "contributors" | "contributing.md" | "code_of_conduct.md" => "👥",
        "security.md" => "🔐",
        "cargo.toml" => "🦀",
        "go.mod" | "go.work" => "🐹",
        "package.json" => "📦",
        "tsconfig.json" | "jsconfig.json" | "deno.json" => "🔧",
        "pyproject.toml" | "setup.py" | "setup.cfg" | "requirements.txt" | "pipfile"
        | "tox.ini" => "🐍",
        "gemfile" => "💎",
        "procfile" | "brewfile" | "vagrantfile" => "🔧",
        "cargo.lock" | "go.sum" | "package-lock.json" | "yarn.lock" | "pnpm-lock.yaml"
        | "bun.lock" | "bun.lockb" | "poetry.lock" | "pipfile.lock" | "gemfile.lock"
        | "composer.lock" | "flake.lock" | "uv.lock" | "mix.lock" => "🔒",
        ".env" | ".envrc" => "🔑",
        ".editorconfig" | ".prettierrc" | ".eslintrc" | ".npmrc" | ".nvmrc" | ".babelrc"
        | ".clang-format" | ".clang-tidy" | ".rustfmt.toml" | "rustfmt.toml" | "clippy.toml"
        | ".prettierignore" | ".eslintignore" | ".stylelintrc" => "🔧",
        ".bashrc" | ".zshrc" | ".profile" | ".bash_profile" | ".zprofile" | ".inputrc" => "🐚",
        "id_rsa" | "id_ed25519" | "id_ecdsa" | "known_hosts" | "authorized_keys" => "🔐",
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
fn by_ext(ext: &str) -> Option<&'static str> {
    Some(match ext {
        // Languages with a mascot or a fitting emoji
        "rs" => "🦀",
        "go" => "🐹",
        "py" | "pyi" | "pyw" | "pyx" => "🐍",
        "ipynb" => "📓",
        "java" => "☕",
        "rb" | "erb" | "rake" | "gemspec" => "💎",
        "php" | "phtml" => "🐘",
        "groovy" | "gradle" => "🐘",
        "lua" | "luau" => "🌙",
        "pl" | "pm" | "t" => "🐪",
        "ml" | "mli" => "🐫",
        "swift" => "🐦",
        "m" | "mm" => "🍎",
        "dart" => "🎯",
        "ex" | "exs" | "heex" | "eex" => "💧",
        "erl" | "hrl" => "📞",
        "gleam" => "⭐",
        "zig" => "⚡",
        "nim" => "👑",
        "nix" => "🧊",
        "cr" => "🔮",
        "elm" => "🌳",
        "hs" | "lhs" => "🎓",
        "r" | "rmd" => "📈",
        "jl" => "🔬",
        "f" | "f90" | "f95" | "for" => "🧮",
        "asm" | "s" | "nasm" => "🔩",
        "sol" => "💠",
        "v" | "sv" | "svh" | "vhd" | "vhdl" => "🔌",
        "wasm" | "wat" => "🧩",
        "vue" => "💚",
        "svelte" => "🧡",
        "astro" => "🚀",
        "jsx" | "tsx" => "🌀",
        // Languages shown by their color
        "js" | "mjs" | "cjs" => "🟨",
        "ts" | "mts" | "cts" => "🟦",
        "c" => "🔵",
        "h" => "🔹",
        "cpp" | "cc" | "cxx" | "c++" | "hpp" | "hh" | "hxx" | "ipp" | "inl" => "🟣",
        "cs" | "csx" => "🟪",
        "fs" | "fsx" | "fsi" => "🔷",
        "vb" => "🟪",
        "kt" | "kts" => "🟣",
        "scala" | "sc" | "sbt" => "🟥",
        "clj" | "cljs" | "cljc" | "edn" => "🟢",
        "d" => "🟥",
        "pas" | "pp" => "🟡",
        "tcl" => "🟤",
        "coffee" => "🟤",
        "lisp" | "el" | "scm" | "rkt" | "lsp" => "🟩",
        "vim" => "🟩",
        "graphql" | "gql" => "💠",
        "proto" | "thrift" | "avsc" | "capnp" => "📡",
        // Shells
        "sh" | "bash" | "zsh" | "fish" | "ksh" | "csh" | "tcsh" | "command" | "awk" | "sed" => "🐚",
        "ps1" | "psm1" | "psd1" => "🐚",
        "bat" | "cmd" => "🦇",
        // Web
        "html" | "htm" | "xhtml" => "🌐",
        "hbs" | "handlebars" | "mustache" | "njk" | "jinja" | "j2" | "liquid" | "ejs" | "pug"
        | "haml" | "slim" | "twig" => "🌐",
        "css" | "scss" | "sass" | "less" | "styl" => "🎨",
        // Data and config
        "json" | "jsonc" | "json5" | "geojson" | "webmanifest" | "ndjson" | "jsonl" => "📋",
        "yaml" | "yml" | "toml" | "ini" | "cfg" | "conf" | "config" | "properties" | "prefs"
        | "desktop" | "service" | "timer" | "socket" | "mount" | "cue" | "dhall" | "jsonnet"
        | "libsonnet" | "nickel" | "ncl" | "kdl" | "ron" => "🔧",
        "env" => "🔑",
        "xml" | "xsd" | "xsl" | "xslt" | "plist" | "csproj" | "fsproj" | "vbproj" | "sln"
        | "props" | "targets" | "resx" | "xaml" | "storyboard" | "xib" => "🔖",
        "tf" | "tfvars" | "hcl" => "🧱",
        "csv" | "tsv" | "psv" | "xls" | "xlsx" | "ods" | "numbers" => "📊",
        "sql" | "psql" | "mysql" | "pgsql" | "prql" | "db" | "sqlite" | "sqlite3" | "mdb"
        | "accdb" | "parquet" | "avro" | "arrow" | "feather" | "orc" | "duckdb" | "rdb" | "h5"
        | "hdf5" => "💽",
        "lock" => "🔒",
        // Docs
        "md" | "markdown" | "mdx" | "mkd" | "rst" | "adoc" | "asciidoc" | "org" | "textile"
        | "wiki" | "pod" | "rdoc" => "📝",
        "txt" | "text" | "log" | "out" => "📃",
        "tex" | "latex" | "sty" | "cls" | "bib" | "bst" | "typ" => "📐",
        "man" | "1" | "2" | "3" | "5" | "7" | "8" => "📃",
        "pdf" => "📕",
        "doc" | "docx" | "odt" | "rtf" | "pages" => "📘",
        "ppt" | "pptx" | "odp" | "key" => "📙",
        "epub" | "mobi" | "djvu" => "📚",
        // Media
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "ico" | "icns" | "tif" | "tiff"
        | "avif" | "heic" | "heif" | "jxl" | "raw" | "cr2" | "nef" | "psd" | "xcf" | "kra"
        | "ai" | "eps" | "tga" | "dds" | "exr" | "hdr" | "qoi" | "pbm" | "pgm" | "ppm" | "svg" => {
            "🌄"
        }
        "blend" | "fbx" | "obj" | "stl" | "gltf" | "glb" | "3ds" | "dae" | "ply" | "usd"
        | "usdz" => "🧊",
        "mp3" | "wav" | "flac" | "ogg" | "oga" | "opus" | "m4a" | "aac" | "aiff" | "aif"
        | "wma" | "mid" | "midi" | "alac" => "🎵",
        "mp4" | "mkv" | "webm" | "mov" | "avi" | "wmv" | "flv" | "m4v" | "mpg" | "mpeg" | "3gp"
        | "ogv" => "🎬",
        "ttf" | "otf" | "woff" | "woff2" | "eot" | "fon" | "fnt" | "bdf" | "pcf" => "🔤",
        // Archives and packages
        "zip" | "tar" | "gz" | "tgz" | "bz2" | "tbz" | "tbz2" | "xz" | "txz" | "zst" | "lz"
        | "lzma" | "lz4" | "7z" | "rar" | "cab" | "z" | "deb" | "rpm" | "apk" | "aab" | "jar"
        | "war" | "ear" | "nupkg" | "whl" | "egg" | "gem" | "crate" | "dmg" | "iso" | "img"
        | "pkg" | "msi" | "appimage" | "flatpak" | "snap" | "vsix" => "📦",
        // Binaries and objects
        "exe" | "dll" | "so" | "dylib" | "a" | "lib" | "o" | "ko" | "elf" | "bin" | "class"
        | "pyc" | "pyo" | "pdb" | "rlib" | "rmeta" => "💾",
        // Security
        "pem" | "crt" | "cer" | "der" | "pub" | "p12" | "pfx" | "csr" | "gpg" | "asc" | "sig"
        | "jks" | "keystore" => "🔐",
        // Patches and diffs
        "diff" | "patch" | "rej" | "orig" => "🩹",
        _ => return None,
    })
}

/// The icon for a file name.
pub fn file_icon(name: &str) -> &'static str {
    let lower = name.to_lowercase();
    if let Some(i) = by_name(&lower) {
        return i;
    }
    if lower.starts_with(".env.") {
        return "🔑";
    }
    if lower.starts_with("license") || lower.starts_with("licence") {
        return "📜";
    }
    if lower.starts_with("readme") {
        return "📖";
    }
    if lower.starts_with("dockerfile") || lower.ends_with(".dockerfile") {
        return "🐳";
    }
    if is_test(&lower) {
        return "🧪";
    }
    if lower.ends_with(".d.ts") {
        return "🟦";
    }
    for compound in [".tar.gz", ".tar.xz", ".tar.bz2", ".tar.zst"] {
        if lower.ends_with(compound) {
            return "📦";
        }
    }
    match lower.rsplit_once('.') {
        Some((stem, e)) if !stem.is_empty() => by_ext(e).unwrap_or(UNKNOWN),
        _ => UNKNOWN,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use unicode_width::UnicodeWidthStr;

    /// Every icon the tables can return.
    fn all_icons() -> Vec<&'static str> {
        let mut v = vec![
            FOLDER_CLOSED,
            FOLDER_OPEN,
            UNKNOWN,
            "🧪",
            "🔑",
            "📜",
            "📖",
            "🐳",
            "🟦",
            "📦",
        ];
        let names = [
            "dockerfile",
            "makefile",
            ".gitignore",
            "license",
            "readme",
            "changelog",
            "authors",
            "security.md",
            "cargo.toml",
            "go.mod",
            "package.json",
            "tsconfig.json",
            "pyproject.toml",
            "gemfile",
            "procfile",
            "cargo.lock",
            ".env",
            ".editorconfig",
            ".bashrc",
            "id_rsa",
        ];
        v.extend(names.iter().filter_map(|n| by_name(n)));
        let exts = [
            "rs", "go", "py", "ipynb", "java", "rb", "php", "gradle", "lua", "pl", "ml", "swift",
            "m", "dart", "ex", "erl", "gleam", "zig", "nim", "nix", "cr", "elm", "hs", "r", "jl",
            "f", "asm", "sol", "v", "wasm", "vue", "svelte", "astro", "tsx", "js", "ts", "c", "h",
            "cpp", "cs", "fs", "vb", "kt", "scala", "clj", "d", "pas", "tcl", "lisp", "vim",
            "graphql", "proto", "sh", "bat", "html", "css", "json", "yaml", "env", "xml", "tf",
            "csv", "sql", "lock", "md", "txt", "tex", "pdf", "docx", "pptx", "epub", "png", "stl",
            "mp3", "mp4", "ttf", "zip", "exe", "pem", "diff",
        ];
        for e in exts {
            v.push(by_ext(e).unwrap_or_else(|| panic!("no icon for .{e}")));
        }
        v
    }

    #[test]
    fn every_icon_is_one_two_column_emoji() {
        for g in all_icons() {
            assert_eq!(
                g.chars().count(),
                1,
                "{g:?} must be one code point (no VS16/ZWJ)"
            );
            assert_eq!(g.width(), 2, "{g:?} must be two columns wide");
        }
    }

    #[test]
    fn names_tests_and_extensions() {
        let cases = [
            ("main.go", "🐹"),
            ("lib.rs", "🦀"),
            ("app.py", "🐍"),
            ("index.html", "🌐"),
            ("App.java", "☕"),
            ("app.rb", "💎"),
            ("index.php", "🐘"),
            ("init.lua", "🌙"),
            ("app.js", "🟨"),
            ("app.ts", "🟦"),
            ("App.tsx", "🌀"),
            ("tree_test.go", "🧪"),
            ("app.spec.ts", "🧪"),
            ("test_api.py", "🧪"),
            ("Dockerfile", "🐳"),
            ("Dockerfile.dev", "🐳"),
            ("Makefile", "🔨"),
            ("Cargo.toml", "🦀"),
            ("Cargo.lock", "🔒"),
            (".gitignore", "🌿"),
            ("LICENSE", "📜"),
            ("LICENSE-APACHE", "📜"),
            ("README.md", "📖"),
            ("notes.md", "📝"),
            (".env.local", "🔑"),
            ("types.d.ts", "🟦"),
            ("release.tar.gz", "📦"),
            ("logo.PNG", "🌄"),
            ("song.flac", "🎵"),
            ("clip.mkv", "🎬"),
            ("data.csv", "📊"),
            ("schema.sql", "💽"),
            ("install.sh", "🐚"),
            ("styles.scss", "🎨"),
            ("config.yaml", "🔧"),
            ("package.json", "📦"),
            ("data.json", "📋"),
            ("cert.pem", "🔐"),
            // unknowns: an unknown extension, no extension, a bare dotfile
            ("weird.xyz", UNKNOWN),
            ("NOTES", UNKNOWN),
            (".somerc", UNKNOWN),
        ];
        for (name, icon) in cases {
            assert_eq!(file_icon(name), icon, "{name}");
        }
    }
}
