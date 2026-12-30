//! Checks that every Rust sample on a page appears in the module that
//! mirrors it, so a page edit that is not copied here fails the gates, and
//! that every page under `docs/` with a Rust sample, and the README, is
//! listed here. The starter samples also appear in the apps under
//! `docs/check/release`, which build against the published release.

/// Each page with Rust samples, by its path from the repository root, and
/// the module that holds them.
const PAGES: &[(&str, &str, &str)] = &[
    (
        "README.md",
        include_str!("../../../../README.md"),
        include_str!("index.rs"),
    ),
    (
        "docs/index.md",
        include_str!("../../../index.md"),
        include_str!("index.rs"),
    ),
    (
        "docs/guide/accessibility.md",
        include_str!("../../../guide/accessibility.md"),
        include_str!("accessibility.rs"),
    ),
    (
        "docs/guide/ads.md",
        include_str!("../../../guide/ads.md"),
        include_str!("ads.rs"),
    ),
    (
        "docs/guide/android.md",
        include_str!("../../../guide/android.md"),
        include_str!("android.rs"),
    ),
    (
        "docs/guide/concepts.md",
        include_str!("../../../guide/concepts.md"),
        include_str!("concepts.rs"),
    ),
    (
        "docs/guide/data-views.md",
        include_str!("../../../guide/data-views.md"),
        include_str!("data_views.rs"),
    ),
    (
        "docs/guide/devtools.md",
        include_str!("../../../guide/devtools.md"),
        include_str!("devtools.rs"),
    ),
    (
        "docs/guide/docking.md",
        include_str!("../../../guide/docking.md"),
        include_str!("docking.rs"),
    ),
    (
        "docs/guide/drag-and-drop.md",
        include_str!("../../../guide/drag-and-drop.md"),
        include_str!("drag_and_drop.rs"),
    ),
    (
        "docs/guide/dynamic-content.md",
        include_str!("../../../guide/dynamic-content.md"),
        include_str!("dynamic_content.rs"),
    ),
    (
        "docs/guide/embedding.md",
        include_str!("../../../guide/embedding.md"),
        include_str!("embedding.rs"),
    ),
    (
        "docs/guide/hot-reload.md",
        include_str!("../../../guide/hot-reload.md"),
        // The page's first sample is the template `cargo smudge new`
        // writes, which the module compiles from the template itself.
        concat!(
            include_str!("hot_reload.rs"),
            include_str!("../../../../crates/cargo-smudge/template/main.rs")
        ),
    ),
    (
        "docs/guide/layout.md",
        include_str!("../../../guide/layout.md"),
        include_str!("layout.rs"),
    ),
    (
        "docs/guide/localization.md",
        include_str!("../../../guide/localization.md"),
        include_str!("localization.rs"),
    ),
    (
        "docs/guide/markdown.md",
        include_str!("../../../guide/markdown.md"),
        include_str!("markdown.rs"),
    ),
    (
        "docs/guide/quick-start.md",
        include_str!("../../../guide/quick-start.md"),
        include_str!("quick_start.rs"),
    ),
    (
        "docs/guide/recipes/custom-drawing.md",
        include_str!("../../../guide/recipes/custom-drawing.md"),
        include_str!("recipe_custom_drawing.rs"),
    ),
    (
        "docs/guide/recipes/dialogs-and-menus.md",
        include_str!("../../../guide/recipes/dialogs-and-menus.md"),
        include_str!("recipe_dialogs_and_menus.rs"),
    ),
    (
        "docs/guide/recipes/settings-form.md",
        include_str!("../../../guide/recipes/settings-form.md"),
        include_str!("recipe_settings_form.rs"),
    ),
    (
        "docs/guide/recipes/tables-and-trees.md",
        include_str!("../../../guide/recipes/tables-and-trees.md"),
        include_str!("recipe_tables_and_trees.rs"),
    ),
    (
        "docs/guide/recipes/work-off-the-ui-thread.md",
        include_str!("../../../guide/recipes/work-off-the-ui-thread.md"),
        concat!(
            include_str!("recipe_worker.rs"),
            include_str!("recipe_worker_view.rs")
        ),
    ),
    (
        "docs/guide/rendering.md",
        include_str!("../../../guide/rendering.md"),
        include_str!("rendering.rs"),
    ),
    (
        "docs/guide/shells.md",
        include_str!("../../../guide/shells.md"),
        include_str!("shells.rs"),
    ),
    (
        "docs/guide/signals.md",
        include_str!("../../../guide/signals.md"),
        include_str!("signals.rs"),
    ),
    (
        "docs/guide/styling.md",
        include_str!("../../../guide/styling.md"),
        include_str!("styling.rs"),
    ),
    (
        "docs/guide/testing.md",
        include_str!("../../../guide/testing.md"),
        include_str!("testing.rs"),
    ),
    (
        "docs/guide/text-and-input.md",
        include_str!("../../../guide/text-and-input.md"),
        include_str!("text_and_input.rs"),
    ),
    (
        "docs/guide/themes.md",
        include_str!("../../../guide/themes.md"),
        include_str!("themes.rs"),
    ),
    (
        "docs/guide/web.md",
        include_str!("../../../guide/web.md"),
        include_str!("web.rs"),
    ),
    (
        "docs/guide/widgets.md",
        include_str!("../../../guide/widgets.md"),
        include_str!("widgets.rs"),
    ),
    (
        "docs/guide/windows.md",
        include_str!("../../../guide/windows.md"),
        include_str!("windows.rs"),
    ),
];

/// The non-blank lines of `text`, without their indentation.
fn lines(text: &str) -> Vec<&str> {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect()
}

/// The bodies of the page's ```rust blocks.
fn rust_blocks(page: &str) -> Vec<String> {
    let mut blocks = Vec::new();
    let mut current: Option<String> = None;
    for line in page.lines() {
        match current.as_mut() {
            None if line.trim_start().starts_with("```rust") => current = Some(String::new()),
            None => {}
            Some(_) if line.trim_start().starts_with("```") => {
                blocks.extend(current.take());
            }
            Some(block) => {
                block.push_str(line);
                block.push('\n');
            }
        }
    }
    blocks
}

/// Whether `source` holds the lines of `block` in a row.
fn holds(source: &str, block: &str) -> bool {
    let block = lines(block);
    block.is_empty()
        || lines(source)
            .windows(block.len())
            .any(|window| window == block.as_slice())
}

#[test]
fn every_page_sample_is_compiled() {
    let mut missing = Vec::new();
    for (page, text, module) in PAGES {
        for (index, block) in rust_blocks(text).iter().enumerate() {
            if !holds(module, block) {
                missing.push(format!("{page}, sample {}", index + 1));
            }
        }
    }
    assert!(
        missing.is_empty(),
        "samples not mirrored in docs/check: {missing:?}"
    );
}

/// The repository root, two levels above this crate.
fn repository_root() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Collects the Markdown files under `dir`, by their path from the
/// repository root, skipping installed packages and generated output.
fn markdown_pages(root: &std::path::Path, dir: &str, pages: &mut Vec<String>) {
    let entries = std::fs::read_dir(root.join(dir)).expect("the docs directory is readable");
    for entry in entries {
        let entry = entry.expect("the docs directory lists its entries");
        let name = entry.file_name().to_string_lossy().into_owned();
        let path = format!("{dir}/{name}");
        if entry.path().is_dir() {
            if name != "node_modules" && !name.starts_with('.') {
                markdown_pages(root, &path, pages);
            }
        } else if name.ends_with(".md") {
            pages.push(path);
        }
    }
}

#[test]
fn every_page_with_rust_samples_is_listed() {
    let root = repository_root();
    let mut pages = vec![String::from("README.md")];
    markdown_pages(&root, "docs", &mut pages);
    let unlisted: Vec<String> = pages
        .into_iter()
        .filter(|page| {
            let text = std::fs::read_to_string(root.join(page)).expect("the page is readable");
            !rust_blocks(&text).is_empty() && !PAGES.iter().any(|(listed, ..)| listed == page)
        })
        .collect();
    assert!(
        unlisted.is_empty(),
        "pages with Rust samples missing from PAGES: {unlisted:?}"
    );
}

/// The release that the docs are written for, as a dependency names it.
const RELEASE: &str = "0.8";

#[test]
fn the_starter_program_matches_its_release_app() {
    let install = format!("cargo add smudge@{RELEASE}\n");
    let readme = include_str!("../../../../README.md");
    let quick_start = include_str!("../../../guide/quick-start.md");
    assert!(readme.contains(&install));
    assert!(quick_start.contains(&install));
    let home = include_str!("../../../.vitepress/theme/components/Home.vue");
    assert!(home.contains(&format!("<code>cargo add smudge@{RELEASE}</code>")));

    let manifest = include_str!("../../release/counter/Cargo.toml");
    assert!(manifest.ends_with(&format!("[dependencies]\nsmudge = \"{RELEASE}\"\n")));
    let app = include_str!("../../release/counter/src/main.rs");
    for page in [readme, include_str!("../../../index.md"), quick_start] {
        assert_eq!(lines(&rust_blocks(page)[0]), lines(app));
    }
}

#[test]
fn every_page_depends_on_the_same_release() {
    let root = repository_root();
    let mut pages = vec![String::from("README.md")];
    markdown_pages(&root, "docs", &mut pages);
    let named = format!("version = \"{RELEASE}\"");
    let mut others = Vec::new();
    for page in pages {
        let text = std::fs::read_to_string(root.join(&page)).expect("the page is readable");
        let dependencies = text.lines().filter(|line| line.starts_with("smudge = "));
        for line in dependencies.filter(|line| !line.contains(&named)) {
            others.push(format!("{page}: {line}"));
        }
    }
    assert!(others.is_empty(), "not for {RELEASE}: {others:?}");
}

#[test]
fn the_markdown_setup_matches_its_release_app() {
    let page = include_str!("../../../guide/markdown.md");
    let setup = page
        .split("```toml\n")
        .nth(1)
        .and_then(|block| block.split("```").next())
        .expect("the page shows a dependency");
    assert!(
        include_str!("../../release/markdown/Cargo.toml").ends_with(setup),
        "docs/check/release/markdown does not build the dependency the page shows: {setup}"
    );
    let sample = &rust_blocks(page)[0];
    assert!(
        holds(
            include_str!("../../release/markdown/tests/showing.rs"),
            sample
        ),
        "docs/check/release/markdown does not hold the page's first sample"
    );
}

#[test]
fn the_devtools_setup_leaves_the_manifest_alone() {
    let page = include_str!("../../../guide/devtools.md");
    assert!(page.contains("```sh\ncargo run --features smudge/devtools\n```"));
    assert!(!page.contains("```sh\ncargo add smudge --features"));
}

/// The `[features]` lines of a manifest, without blank lines or indentation.
fn feature_lines(manifest: &str) -> Vec<&str> {
    manifest
        .split("[features]")
        .nth(1)
        .unwrap_or("")
        .lines()
        .map(str::trim)
        .take_while(|line| !line.starts_with('['))
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .collect()
}

#[test]
fn the_facade_feature_table_lists_every_public_feature_once() {
    let page = include_str!("../../../reference/features.md");
    let mut listed: Vec<&str> = page
        .split("## `smudge`\n")
        .nth(1)
        .and_then(|rest| rest.split("\n## ").next())
        .expect("the page has the facade's table")
        .lines()
        .filter_map(|line| line.strip_prefix("| `")?.split('`').next())
        .collect();
    let mut public: Vec<&str> = feature_lines(include_str!("../../../../crates/smudge/Cargo.toml"))
        .into_iter()
        .filter_map(|line| line.split_once(" = "))
        .map(|(name, _)| name)
        .filter(|name| *name != "default" && !name.starts_with('_'))
        .collect();
    listed.sort_unstable();
    public.sort_unstable();
    assert_eq!(listed, public);
}

/// The `smudge = { ... }` dependency line of a manifest, without the
/// `version` or `path` key, which differ between the guide and the consumer.
fn smudge_dependency(manifest: &str) -> String {
    let line = manifest
        .lines()
        .map(str::trim)
        .find(|line| line.starts_with("smudge = {"))
        .unwrap_or("");
    line.split(", ")
        .filter(|part| !part.contains("version =") && !part.contains("path ="))
        .collect::<Vec<_>>()
        .join(", ")
        .replace("smudge = { ", "smudge = {")
}

#[test]
fn the_small_binary_forwarding_sample_matches_the_built_consumer() {
    let page = include_str!("../../../guide/small-binary.md");
    let consumer = include_str!("../../../../tests/consumers/guide-app/Cargo.toml");
    let sample = page
        .split("```toml")
        .find(|block| block.contains("[features]"))
        .and_then(|block| block.split("```").next())
        .expect("the page shows a forwarding manifest with a [features] table");
    assert_eq!(
        feature_lines(sample),
        feature_lines(consumer),
        "the guide's forwarding features differ from tests/consumers/guide-app, which check.sh builds"
    );
    assert_eq!(
        smudge_dependency(sample),
        smudge_dependency(consumer),
        "the guide's smudge dependency differs from tests/consumers/guide-app, which check.sh builds"
    );
}

#[test]
fn the_small_binary_samples_for_one_window_system_name_its_feature_alone() {
    let page = include_str!("../../../guide/small-binary.md");
    let consumer = include_str!("../../../../tests/consumers/native-linux/Cargo.toml");
    for system in ["wayland", "x11"] {
        let sample = page
            .split("```toml")
            .find(|block| block.contains(&format!("\"{system}\"")))
            .expect("the page shows how to build for one window system");
        let expected = smudge_dependency(consumer).replace('[', &format!("[\"{system}\", "));
        assert_eq!(smudge_dependency(sample), expected);
    }
}

/// What stands in `text` between `from` and the next `to`.
fn between<'a>(text: &'a str, from: &str, to: &str) -> &'a str {
    let rest = text.split_once(from).map(|(_, rest)| rest);
    let part = rest.and_then(|rest| rest.split_once(to));
    part.expect("the source still has the part to compare").0
}

#[test]
fn the_table_of_what_works_where_matches_the_code() {
    let core = include_str!("../../../../crates/smudge-core/src/window/attributes.rs");
    let wayland = concat!(
        include_str!("../../../../crates/smudge-platform/src/wayland.rs"),
        include_str!("../../../../crates/smudge-platform/src/wayland/toplevel.rs")
    );
    let x11 = include_str!("../../../../crates/smudge-platform/src/x11/manager.rs");
    let winit = include_str!("../../../../crates/smudge-platform/src/backend/winit.rs");
    let winit = between(winit, "fn capabilities(", "\n    }\n");
    let mut lists = winit.split("&[\n").skip(1).filter_map(|list| {
        let (names, _) = list.split_once(']')?;
        Some(names)
    });
    let windows = lists.next().expect("the list for Windows");
    let macos = lists.nth(1).expect("the list for macOS");
    let backend = include_str!("../../../../crates/smudge-platform/src/backend.rs");
    let android = between(backend, "if window.has_input_method() => {", "}");
    let systems = [
        ("Wayland", wayland),
        ("X11", x11),
        ("Windows", windows),
        ("macOS", macos),
        ("Android", android),
    ];

    let page = include_str!("../../../reference/limits.md");
    let table = between(page, "## What works where", "These have no `Capability`");
    let rows = table.lines().filter(|line| line.starts_with('|'));
    let rows: Vec<Vec<&str>> = rows
        .map(|line| line.trim_matches('|').split('|').map(str::trim).collect())
        .collect();
    let names = between(core, "pub enum Capability {", "\n}").lines();
    for name in names.filter_map(|line| line.trim().strip_suffix(',')) {
        if name.contains(' ') {
            continue;
        }
        let row = rows
            .iter()
            .find(|row| row[0].contains(&format!("`{name}`")))
            .unwrap_or_else(|| panic!("the table has no row for {name}"));
        let named = format!("Capability::{name}");
        let ends = |rest: &str| !rest.starts_with(|next: char| next.is_alphanumeric());
        for (system, source) in systems {
            let column = rows[0].iter().position(|title| *title == system);
            let cell = row[column.expect("the table has a column for each system")];
            let has = source.split(&named).skip(1).any(ends);
            assert_eq!(cell != "No", has, "{name} on {system}: {cell}");
        }
    }
}

/// `bytes` with a comma between groups of three digits, as the guide writes
/// sizes.
fn grouped(bytes: u64) -> String {
    let digits = bytes.to_string();
    let mut text = String::new();
    for (index, digit) in digits.char_indices() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            text.push(',');
        }
        text.push(digit);
    }
    text
}

#[test]
fn the_size_guide_measures_an_ordinary_consumer_and_quotes_its_table() {
    let page = include_str!("../../../guide/small-binary.md");
    let section = page
        .split("## Measured sizes")
        .nth(1)
        .and_then(|rest| rest.split("\n### ").next())
        .expect("the page has the measured sizes");
    assert!(section.contains("cp ../smudge/crates/smudge/examples/lists.rs src/main.rs\n"));
    assert!(!section.contains("-p smudge"));

    let rows: Vec<[u64; 2]> = section
        .lines()
        .filter_map(|line| {
            let mut sizes = line
                .split('|')
                .filter_map(|cell| cell.trim().replace(',', "").parse().ok());
            Some([sizes.next()?, sizes.next()?])
        })
        .collect();
    let [defaults, no_a11y, no_faces, _, both] = rows[..] else {
        panic!("the table has five measured rows: {rows:?}");
    };
    let quoted = [
        format!(
            "from {} to {} bytes",
            grouped(defaults[0]),
            grouped(defaults[1])
        ),
        difference("feature costs", defaults, no_a11y),
        difference("discovery saves", defaults, no_faces),
        difference("bundled faces costs", both, defaults),
    ];
    for quote in quoted {
        assert!(page.contains(&quote), "the page does not say: {quote}");
    }
}

/// How the guide words the difference between two rows of its table.
fn difference(verb: &str, larger: [u64; 2], smaller: [u64; 2]) -> String {
    format!(
        "{verb} {} bytes on the default release profile and {} on the size profile",
        grouped(larger[0] - smaller[0]),
        grouped(larger[1] - smaller[1])
    )
}

/// Verifies all live CSS fences, including intentional diagnostic examples.
#[test]
fn css_fences_match_the_documented_diagnostics() {
    use smudge::core::stylesheet::Stylesheet;

    let root = repository_root();
    let mut pages = Vec::new();
    for dir in ["docs/guide", "docs/reference"] {
        markdown_pages(&root, dir, &mut pages);
    }
    let mut examples = [0, 0];
    for path in pages {
        let text = std::fs::read_to_string(root.join(&path)).expect("the page is readable");
        let mut lines = text.lines().enumerate();
        while let Some((index, line)) = lines.next() {
            let mut info = line.split_whitespace();
            if info.next() != Some("```css") {
                continue;
            }
            let mistake = info.any(|item| item == "mistake");
            let mut css = String::new();
            loop {
                let (_, line) = lines
                    .next()
                    .unwrap_or_else(|| panic!("{path}: unclosed CSS block"));
                if line.trim() == "```" {
                    break;
                }
                css.push_str(line);
                css.push('\n');
            }
            let source = format!("{path}:{}", index + 1);
            let sheet = Stylesheet::parse(&source, &css);
            assert_eq!(
                sheet.diagnostics().is_empty(),
                !mistake,
                "{source}: {css}\n{:?}",
                sheet.diagnostics()
            );
            examples[usize::from(mistake)] += 1;
        }
    }
    assert!(examples.into_iter().all(|n| n > 0));
}

/// The names after each `--test` of the line that runs the browser tests.
fn browser_tests(text: &str) -> Vec<&str> {
    text.lines()
        .find(|line| line.contains("--manifest-path tests/web/Cargo.toml --target"))
        .map(|line| line.split("--test ").skip(1).map(str::trim).collect())
        .unwrap_or_default()
}

#[test]
fn the_web_guide_matches_the_browser_tests_and_the_size_budget() {
    let page = include_str!("../../../guide/web.md");
    let ci = include_str!("../../../../.github/workflows/ci.yml");
    let tests = browser_tests(ci);
    assert_eq!(
        tests,
        browser_tests(include_str!("../../../../tests/web/README.md"))
    );
    let listed: Vec<&str> = page
        .split("## Browser smoke tests")
        .nth(1)
        .expect("the page describes the browser tests")
        .lines()
        .filter_map(|line| line.strip_prefix("| `")?.split('`').next())
        .collect();
    assert_eq!(listed, tests);

    assert!(ci.contains("budget=2460000\n"));
    assert!(ci.contains("if (( bytes > budget )); then"));
    assert!(page.contains("larger than 2,460,000 bytes"));

    let flags = "--all-features -Oz --reorder-functions-by-name";
    let command = format!("wasm-opt {flags}`");
    assert!(ci.contains(&format!("wasm-opt\" {flags} ")));
    assert!(page.contains(&command));
    assert!(include_str!("../../../../tests/web/README.md").contains(&command));
}

#[test]
fn the_style_name_tables_and_all_default_selectors_agree() {
    use std::collections::BTreeSet;

    let sheets = [
        smudge::core::default_stylesheet(),
        smudge::widgets::default_stylesheet(),
        smudge::text::default_stylesheet(),
        smudge::markdown::default_stylesheet(),
        smudge::core::stylesheet::Stylesheet::parse_default(
            "window_frame.css",
            include_str!("../../../../crates/smudge-widgets/src/window_frame.css"),
        ),
        smudge::core::stylesheet::Stylesheet::parse_default(
            "chart.css",
            include_str!("../../../../crates/smudge-widgets/src/chart.css"),
        ),
        smudge::core::stylesheet::Stylesheet::parse_default(
            "calendar.css",
            include_str!("../../../../crates/smudge-widgets/src/calendar.css"),
        ),
        smudge::core::stylesheet::Stylesheet::parse_default(
            "choices.css",
            include_str!("../../../../crates/smudge-widgets/src/choices.css"),
        ),
        smudge::core::stylesheet::Stylesheet::parse_default(
            "terminal.css",
            include_str!("../../../../crates/smudge-widgets/src/terminal/terminal.css"),
        ),
    ];
    let mut selected = BTreeSet::new();
    for sheet in &sheets {
        assert!(sheet.diagnostics().is_empty(), "{:?}", sheet.diagnostics());
        selected.extend(sheet.style_names());
    }
    let mut listed = BTreeSet::new();
    for line in include_str!("../../../reference/style-names.md").lines() {
        if let Some(row) = line.trim().strip_prefix('|') {
            let cell = row.split('|').next().unwrap_or_default().trim();
            if cell.starts_with('`') {
                for name in cell.split(',') {
                    let name = name.trim().trim_matches('`');
                    assert!(listed.insert(name), "duplicate style name: {name}");
                }
            }
        }
    }
    assert_eq!(
        listed,
        selected,
        "missing: {:?}, unselected: {:?}",
        selected.difference(&listed).collect::<Vec<_>>(),
        listed.difference(&selected).collect::<Vec<_>>()
    );
}

#[test]
fn the_example_themes_supply_complete_desktop_palettes() {
    use smudge::core::{App, AppConfig, RepaintMode, stylesheet::Stylesheet};
    use smudge::prelude::*;
    use std::collections::BTreeSet;

    let dir = repository_root().join("crates/smudge/examples/themes");
    let mut checked = BTreeSet::new();
    for file in std::fs::read_dir(dir).expect("the sample directory is readable") {
        let path = file.expect("the directory lists its entries").path();
        if path.extension().is_none_or(|ext| ext != "css") {
            continue;
        }
        let name = path
            .file_name()
            .and_then(|s| s.to_str())
            .expect("a sample theme has a UTF-8 name");
        let css = std::fs::read_to_string(&path).expect("the sample theme is readable");
        let sheet = Stylesheet::parse(name, &css);
        assert!(
            sheet.diagnostics().is_empty(),
            "{name}: {:?}",
            sheet.diagnostics()
        );
        if name == "paper.css" {
            assert!(include_str!("../../../guide/desktop-themes.md").contains(&css));
        }
        checked.insert(name.to_owned());
        let mut app = App::new(
            AppConfig {
                viewport: Size {
                    width: 64.0,
                    height: 48.0,
                },
                scale: 1.0,
                clear_color: ColorToken::WINDOW.into(),
                repaint: RepaintMode::Damage,
            },
            panel,
        );
        app.set_desktop_stylesheets(vec![sheet]);
        for scheme in [ColorScheme::Light, ColorScheme::Dark] {
            app.set_color_scheme(Some(scheme));
            app.frame();
            let diagnostics = app.desktop_theme_status().diagnostics;
            assert!(diagnostics.is_empty(), "{name}: {diagnostics:?}");
            let mut root = None;
            app.visit_tree(|node| root = Some(node.id));
            let styles = app
                .node_details(root.expect("the test panel is mounted"))
                .expect("the test panel has details")
                .styles;
            let supplied: BTreeSet<_> = styles
                .rules
                .iter()
                .filter(|r| r.origin == "desktop")
                .flat_map(|rule| rule.declarations.iter())
                .map(|declaration| declaration.property.as_str())
                .collect();
            for token in Theme::light().custom_properties().map(|(key, _)| key) {
                assert!(
                    supplied.contains(format!("--{token}").as_str()),
                    "{name}: missing --{token}"
                );
            }
        }
    }
    for required in ["paper.css", "slate.css", "high-contrast.css"] {
        assert!(checked.contains(required), "missing theme: {required}");
    }
}
