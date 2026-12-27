//! Reusable model for searchable select overlays (settings and history filters, spec §12).

/// Logical owner of the currently open searchable select overlay.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelectKind {
    SettingsLanguage,
    SettingsThemePreset,
    SettingsModel,
    SettingsPreset,
    HistoryProject,
    HistoryState,
}

/// One selectable option: stable machine value and localized display label.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SelectOption {
    pub value: String,
    pub label: String,
}

/// State of one open searchable select overlay.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchSelect {
    kind: SelectKind,
    title: String,
    placeholder: String,
    query: String,
    options: Vec<SelectOption>,
    selected: Option<String>,
    empty_text: String,
}

impl SearchSelect {
    /// Builds a select overlay with the given title, search placeholder, options and selection.
    pub fn new(
        kind: SelectKind,
        title: impl Into<String>,
        placeholder: impl Into<String>,
        options: Vec<SelectOption>,
        selected: Option<String>,
        empty_text: impl Into<String>,
    ) -> Self {
        Self {
            kind,
            title: title.into(),
            placeholder: placeholder.into(),
            query: String::new(),
            options,
            selected,
            empty_text: empty_text.into(),
        }
    }

    /// Which setting/filter this select edits.
    pub fn kind(&self) -> SelectKind {
        self.kind
    }

    /// Heading shown at the top of the overlay.
    pub fn title(&self) -> &str {
        &self.title
    }

    /// Placeholder of the search input.
    pub fn placeholder(&self) -> &str {
        &self.placeholder
    }

    /// Current search query.
    pub fn query(&self) -> &str {
        &self.query
    }

    /// All options in display order, before filtering.
    pub fn options(&self) -> &[SelectOption] {
        &self.options
    }

    /// Value of the currently selected option, if any.
    pub fn selected(&self) -> Option<&str> {
        self.selected.as_deref()
    }

    /// Text shown when no option matches the query.
    pub fn empty_text(&self) -> &str {
        &self.empty_text
    }

    /// Replaces the search query.
    pub fn set_query(&mut self, query: String) {
        self.query = query;
    }

    /// Options matching the current query, preserving display order.
    ///
    /// Matching is a case-insensitive substring check against both the label and the value;
    /// a blank query returns every option.
    pub fn filtered(&self) -> Vec<&SelectOption> {
        let query = self.query.trim().to_lowercase();
        self.options
            .iter()
            .filter(|option| {
                query.is_empty()
                    || option.label.to_lowercase().contains(&query)
                    || option.value.to_lowercase().contains(&query)
            })
            .collect()
    }

    /// Value of the first matching option, used by Enter to pick the best match.
    pub fn first_filtered_value(&self) -> Option<&str> {
        self.filtered().first().map(|option| option.value.as_str())
    }

    /// Value committed by Enter: the first filter match for a non-blank query, or the
    /// currently selected value when the query is blank.
    pub fn enter_value(&self) -> Option<&str> {
        if self.query.trim().is_empty() {
            self.selected()
        } else {
            self.first_filtered_value()
        }
    }
}
