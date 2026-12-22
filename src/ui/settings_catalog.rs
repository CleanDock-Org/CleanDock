//! Edit this file to rename or reorder Settings categories and sections.
//! Page identifiers are independent of labels and never persisted as display text.

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum SettingsTab {
    System,
    Appearance,
    ControlCenter,
    Updates,
    About,
    Privacy,
    Issues,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) enum GeneralPage {
    #[default]
    Home,
    Taskbar,
    Notifications,
    Startup,
    Shortcuts,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) enum DesktopPage {
    #[default]
    Home,
    Personalization,
    DockIcons,
    Topbar,
    Motion,
    Contents,
    Launcher,
    Display,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) enum InfoPage {
    #[default]
    Home,
    First,
    Second,
    Fourth,
    Fifth,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NavIcon {
    Gear,
    Sliders,
    Sun,
    Refresh,
    Chevron,
    UpdateCheck,
}

#[derive(Clone, Copy)]
pub(crate) struct Section<P> {
    pub page: P,
    pub label: &'static str,
    pub icon: NavIcon,
    pub keywords: &'static str,
    pub detail: &'static str,
}

impl<P> Section<P> {
    const fn new(page: P, label: &'static str, icon: NavIcon, keywords: &'static str) -> Self {
        Self {
            page,
            label,
            icon,
            keywords,
            detail: "",
        }
    }

    const fn with_detail(mut self, detail: &'static str) -> Self {
        self.detail = detail;
        self
    }
}

struct TabDefinition {
    tab: SettingsTab,
    label: &'static str,
    description: &'static str,
    id: &'static str,
}

// Move complete rows to change sidebar order. The first entry is the default tab.
// IDs are stable internal keys, not display names.
const TABS: &[TabDefinition; 7] = &[
    TabDefinition {
        tab: SettingsTab::System,
        label: "General",
        description: "Broad system-wide preferences",
        id: "general-subpage",
    },
    TabDefinition {
        tab: SettingsTab::Appearance,
        label: "Desktop & Dock",
        description: "Customize your desktop, dock, and application experience.",
        id: "desktop-subpage",
    },
    TabDefinition {
        tab: SettingsTab::ControlCenter,
        label: "Control Center",
        description: "Customize quick controls, sound, display, and media.",
        id: "control-center-subpage",
    },
    TabDefinition {
        tab: SettingsTab::Updates,
        label: "App Updates",
        description: "Keep DesktopUI up to date.",
        id: "updates-subpage",
    },
    TabDefinition {
        tab: SettingsTab::About,
        label: "About",
        description: "Learn more about DesktopUI.",
        id: "about-subpage",
    },
    TabDefinition {
        tab: SettingsTab::Privacy,
        label: "Privacy & Safety",
        description: "Permissions, recovery, backups and diagnostics.",
        id: "privacy-safety",
    },
    TabDefinition {
        tab: SettingsTab::Issues,
        label: "Issues",
        description: "Report problems or request improvements on GitHub.",
        id: "issues",
    },
];

impl Default for SettingsTab {
    fn default() -> Self {
        TABS[0].tab
    }
}

impl SettingsTab {
    pub(crate) const ALL: [Self; TABS.len()] = [
        TABS[0].tab,
        TABS[1].tab,
        TABS[2].tab,
        TABS[3].tab,
        TABS[4].tab,
        TABS[5].tab,
        TABS[6].tab,
    ];

    fn definition(self) -> &'static TabDefinition {
        TABS.iter()
            .find(|entry| entry.tab == self)
            .expect("Missing Settings tab definition")
    }

    pub(crate) fn label(self) -> &'static str {
        self.definition().label
    }
    pub(crate) fn description(self) -> &'static str {
        self.definition().description
    }
    pub(crate) fn id(self) -> &'static str {
        self.definition().id
    }
}

// Edit the label (second argument), icon, or keywords. Moving rows changes order.
// The same entries power the menu, page heading, search and contextual links.
pub(crate) const GENERAL: &[Section<GeneralPage>] = &[
    Section::new(GeneralPage::Startup, "Startup & Maintenance", NavIcon::Refresh, "startup maintenance diagnostics backup export import welcome launch sign in logging protection security integrity recovery layout lock snapshots backups").with_detail("Control how DesktopUI starts and keep your setup running smoothly."),
    Section::new(GeneralPage::Taskbar, "Taskbar Integration", NavIcon::Sliders, "taskbar integration floating replacement restore prevent native taskbar edge reveal").with_detail("Choose how DesktopUI works with the Windows taskbar."),
    Section::new(GeneralPage::Shortcuts, "Keyboard Shortcuts", NavIcon::Sliders, "shortcuts hotkeys keyboard play pause next previous track media key").with_detail("Customize the keys that control your launcher and media."),
    Section::new(GeneralPage::Notifications, "Notifications", NavIcon::Gear, "notifications notification badges quiet attention wiggle flash update alerts do not disturb history").with_detail("Manage attention alerts, badges and notification privacy."),
];

pub(crate) const DESKTOP: &[Section<DesktopPage>] = &[
    Section::new(DesktopPage::Personalization, "Appearance", NavIcon::Sun, "appearance theme dark light adaptive glass opacity classic settings layout appearance preview live dock preview glass optical depth highlights dynamic transparency accent presets directional light dock separators custom separators").with_detail("Choose a theme, dock style and visual effects."),
    Section::new(DesktopPage::DockIcons, "Dock & Icons", NavIcon::Sliders, "dock icons icon size shape magnification radius resize drag to remove focus indicator spacing height custom icon color tint indicator tooltip size opacity scroll cycle middle click shift click icon shadows magnification falloff").with_detail("Fine-tune the shape, size and spacing of your dock."),
    Section::new(DesktopPage::Topbar, "Topbar", NavIcon::Sliders, "topbar top bar menu bar battery percentage clock visibility").with_detail("Customize TopBar controls, visibility and clock."),
    Section::new(DesktopPage::Motion, "Animations & Performance", NavIcon::Refresh, "motion animation performance low-resource preview rendering battery saver reduced motion gaming hover delay elastic magnification reveal entrance exit reorder focus profile gaming adaptive refresh fps frame rate ceiling indicator fade badge animation").with_detail("Balance smooth movement with system resource usage."),
    Section::new(DesktopPage::Contents, "Dock Items", NavIcon::Gear, "contents jump list recent destinations show desktop fan folders recycle clock media widgets running indicators separators application rules file drop tray virtual desktops temporary pins undo unpin frequent apps minimize other apps separator aliases backup saved window placement restore group startup shortcut workspace menu downloads stack stack sort columns folder copy minimized tiles running order").with_detail("Choose the apps, shortcuts and status indicators on your dock."),
    Section::new(DesktopPage::Launcher, "App Launcher", NavIcon::Chevron, "launcher calculator documents quick commands search filter recent limit aliases windows settings search frequent apps recent first application sources hide from launcher").with_detail("Customize search, recent documents and quick actions."),
    Section::new(DesktopPage::Display, "Position & Display", NavIcon::Sliders, "display position auto-hide fullscreen reserve dock visibility monitor screen edge multi monitor multiple displays cursor display reveal sensitivity foreground hide second third identify displays refresh displays monitor name resolution scaling dpi refresh rate hz margin independent appearance opacity icon size").with_detail("Manage dock placement, visibility and screen space."),
];

pub(crate) const UPDATES: &[Section<InfoPage>] = &[
    Section::new(
        InfoPage::First,
        "Check for Updates",
        NavIcon::UpdateCheck,
        "check for updates update now download install latest version last checked installed version update notifications auto check retry check retry download",
    )
    .with_detail("See your installed version and check for a newer release."),
    Section::new(
        InfoPage::Second,
        "Manage update preferences",
        NavIcon::Sliders,
        "automatic updates update preferences beta preview channel",
    )
    .with_detail("Choose how DesktopUI checks for and receives releases."),
    Section::new(
        InfoPage::Fourth,
        "What's new",
        NavIcon::Chevron,
        "release notes changelog what's new",
    )
    .with_detail("Discover highlights from the version you have installed."),
];

pub(crate) const ABOUT: &[Section<InfoPage>] = &[
    Section::new(
        InfoPage::First,
        "View application details",
        NavIcon::Gear,
        "application information version build credits source code",
    )
    .with_detail("View your installed version and build information."),
    Section::new(
        InfoPage::Second,
        "System information",
        NavIcon::Sliders,
        "device system information processor graphics memory windows",
    )
    .with_detail("View your Windows device and hardware details."),
    Section::new(
        InfoPage::Fourth,
        "Help & Support",
        NavIcon::Chevron,
        "help support diagnostics compatibility",
    )
    .with_detail("Find troubleshooting details and compatibility information."),
    Section::new(
        InfoPage::Fifth,
        "Legal & Privacy",
        NavIcon::Gear,
        "legal privacy terms policy",
    )
    .with_detail("Review the terms and privacy policy for DesktopUI."),
];

pub(crate) fn label<P: Copy + Eq>(entries: &[Section<P>], page: P) -> &'static str {
    entries
        .iter()
        .find(|entry| entry.page == page)
        .expect("Missing Settings section definition")
        .label
}

pub(crate) fn location<P: Copy + Eq>(tab: SettingsTab, entries: &[Section<P>], page: P) -> String {
    format!("{} → {}", tab.label(), label(entries, page))
}

// Case, whitespace, ampersands, hyphens and punctuation should not make a
// user's search fail. The visible name ranks ahead of legacy synonyms.
fn normalize(value: &str) -> String {
    value
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_lowercase)
        .collect::<Vec<_>>()
        .join(" ")
}

pub(crate) fn find<P: Copy>(entries: &[Section<P>], query: &str) -> Option<P> {
    let query = normalize(query);
    if query.is_empty() {
        return None;
    }
    entries
        .iter()
        .filter_map(|entry| {
            let name = normalize(entry.label);
            let keywords = normalize(entry.keywords);
            let score = if name == query {
                0
            } else if name.starts_with(&query) {
                1
            } else if name.contains(&query) {
                2
            } else if keywords.contains(&query) {
                3
            } else if query
                .split_whitespace()
                .all(|token| name.contains(token) || keywords.contains(token))
            {
                4
            } else {
                return None;
            };
            Some((score, entry.page))
        })
        .min_by_key(|(score, _)| *score)
        .map(|(_, page)| page)
}

pub(crate) fn destination<P: Copy + Default>(
    tab: SettingsTab,
    entries: &[Section<P>],
    query: &str,
) -> P {
    if normalize(tab.label()) == normalize(query) {
        P::default()
    } else {
        find(entries, query).unwrap_or_default()
    }
}

/// The displayed search result names the destination, not just its category.
pub(crate) fn result_label(tab: SettingsTab, query: &str) -> &'static str {
    if query.trim().is_empty() || normalize(tab.label()) == normalize(query) {
        return tab.label();
    }
    match tab {
        SettingsTab::System => find(GENERAL, query).map(|page| label(GENERAL, page)),
        SettingsTab::Appearance => find(DESKTOP, query).map(|page| label(DESKTOP, page)),
        SettingsTab::Updates => find(UPDATES, query).map(|page| label(UPDATES, page)),
        SettingsTab::About => find(ABOUT, query).map(|page| label(ABOUT, page)),
        SettingsTab::ControlCenter | SettingsTab::Privacy | SettingsTab::Issues => None,
    }
    .unwrap_or_else(|| tab.label())
}

pub(crate) fn matches(tab: SettingsTab, query: &str) -> bool {
    let q = normalize(query);
    if q.is_empty()
        || normalize(tab.label()).contains(&q)
        || normalize(tab.description()).contains(&q)
    {
        return true;
    }
    match tab {
        SettingsTab::System => find(GENERAL, query).is_some(),
        SettingsTab::Appearance => find(DESKTOP, query).is_some(),
        SettingsTab::Updates => find(UPDATES, query).is_some(),
        SettingsTab::About => find(ABOUT, query).is_some(),
        SettingsTab::Privacy => "permissions privacy safety recovery emergency restore backups import export diagnostics performance setup support rollback".contains(&q),
        SettingsTab::Issues => "issues github bug reports problems reproduction suggestions feature requests support".contains(&q),
        SettingsTab::ControlCenter => "control center wifi bluetooth airplane night light display brightness sound volume media acrylic".contains(&q),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn verify<P: Copy + Eq + std::fmt::Debug>(entries: &[Section<P>]) {
        for (index, entry) in entries.iter().enumerate() {
            assert!(!entry.label.trim().is_empty());
            assert!(
                !entries[..index].iter().any(|other| other.page == entry.page
                    || normalize(other.label) == normalize(entry.label))
            );
            assert_eq!(find(entries, entry.label), Some(entry.page));
        }
    }

    #[test]
    fn catalog_is_unique_and_all_display_names_are_searchable() {
        for (i, tab) in SettingsTab::ALL.iter().enumerate() {
            assert!(!SettingsTab::ALL[..i].contains(tab));
            assert!(!SettingsTab::ALL[..i]
                .iter()
                .any(|other| other.id() == tab.id()
                    || normalize(other.label()) == normalize(tab.label())));
            assert!(matches(*tab, tab.label()));
        }
        verify(GENERAL);
        verify(DESKTOP);
        verify(UPDATES);
        verify(ABOUT);
        for page in [
            GeneralPage::Taskbar,
            GeneralPage::Notifications,
            GeneralPage::Startup,
            GeneralPage::Shortcuts,
        ] {
            assert!(GENERAL.iter().any(|entry| entry.page == page));
        }
        for page in [
            DesktopPage::Personalization,
            DesktopPage::DockIcons,
            DesktopPage::Topbar,
            DesktopPage::Motion,
            DesktopPage::Contents,
            DesktopPage::Launcher,
            DesktopPage::Display,
        ] {
            assert!(DESKTOP.iter().any(|entry| entry.page == page));
        }
        for page in [InfoPage::First, InfoPage::Second, InfoPage::Fourth] {
            assert!(UPDATES.iter().any(|entry| entry.page == page));
            assert!(ABOUT.iter().any(|entry| entry.page == page));
        }
        assert!(ABOUT.iter().any(|entry| entry.page == InfoPage::Fifth));
    }

    #[test]
    fn rename_and_reorder_do_not_change_identity_or_icon() {
        let entries = [
            Section::new(InfoPage::Second, "Preferences", NavIcon::Sliders, "channel"),
            Section::new(
                InfoPage::First,
                "Find a new version",
                NavIcon::UpdateCheck,
                "check for updates",
            ),
        ];
        assert_eq!(find(&entries, "Find a new version"), Some(InfoPage::First));
        assert_eq!(find(&entries, "check for updates"), Some(InfoPage::First));
        assert_eq!(entries[1].icon, NavIcon::UpdateCheck);
        assert_eq!(label(&entries, InfoPage::First), "Find a new version");
        assert_eq!(find(DESKTOP, "Auto hide"), Some(DesktopPage::Display));
        assert_eq!(
            result_label(SettingsTab::Appearance, "auto hide"),
            label(DESKTOP, DesktopPage::Display)
        );
        assert_eq!(
            find(GENERAL, "  KEYBOARD   shortcuts "),
            Some(GeneralPage::Shortcuts)
        );
    }
}
