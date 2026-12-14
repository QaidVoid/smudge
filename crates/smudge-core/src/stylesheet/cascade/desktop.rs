//! Desktop filtering happens before indexing, including for inactive media.
//! One report covers the file reads, the parse and the resulting cascade.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;

use crate::diagnostics::warn;
use crate::stylesheet::{CssValue, Declaration, Diagnostic, Property, Stylesheet};

const WARNING_LIMIT: usize = 20;

/// The diagnostic state of one desktop origin, shared with the cascade.
#[derive(Clone)]
pub(crate) struct DesktopLoad(Rc<RefCell<Report>>);

#[derive(Default)]
struct Report {
    count: usize,
    finished: bool,
    /// Only the index's immutable desktop copies can own these declarations.
    /// Record identities after filtering, never dereference them and replace
    /// the whole table with the sheets. Names and offsets alone cannot tell
    /// a desktop declaration from an app using the same source.
    dynamic: HashMap<*const Declaration, bool>,
    #[cfg(feature = "devtools")]
    status: crate::inspect::DesktopThemeStatus,
}

impl DesktopLoad {
    /// Keeps the valid appearance declarations and the errors in load order.
    pub(crate) fn prepare(
        paths: Vec<PathBuf>,
        files: Vec<Result<Stylesheet, Diagnostic>>,
        mut first_announcement: impl FnMut(&Stylesheet) -> bool,
    ) -> (Vec<Stylesheet>, Self) {
        let mut report = Report::default();
        #[cfg(feature = "devtools")]
        {
            report.status.paths = paths;
        }
        #[cfg(not(feature = "devtools"))]
        drop(paths);
        let mut sheets = Vec::new();
        for file in files {
            match file {
                Ok(mut sheet) => {
                    let announce = !sheet.diagnostics().is_empty() && first_announcement(&sheet);
                    report.filter(&mut sheet, announce);
                    sheets.push(sheet);
                }
                Err(error) => report.record(error),
            }
        }
        (sheets, Self(Rc::new(RefCell::new(report))))
    }

    /// Ends the initial warning batch after synchronous style resolution.
    pub(crate) fn finish(&self) {
        let mut report = self.0.borrow_mut();
        report.finished = true;
        if report.count > WARNING_LIMIT {
            warn(&format!(
                "{} more desktop theme diagnostics",
                report.count - WARNING_LIMIT
            ));
        }
    }

    /// Claims only diagnostics from this load's immutable declarations.
    pub(super) fn warn(&self, decl: &Declaration, reason: &'static str) -> bool {
        let mut report = self.0.borrow_mut();
        let Some(reported) = report.dynamic.get_mut(&std::ptr::from_ref(decl)) else {
            return false;
        };
        if !*reported {
            *reported = true;
            report.record(diagnostic(decl, reason.to_owned()));
        }
        true
    }

    /// Includes any conditional declarations that first applied after loading.
    #[cfg(feature = "devtools")]
    pub(crate) fn status(&self) -> crate::inspect::DesktopThemeStatus {
        self.0.borrow().status.clone()
    }

    #[cfg(feature = "devtools")]
    pub(crate) fn diagnostic_count(&self) -> u64 {
        self.0.borrow().status.diagnostics.len() as u64
    }
}

impl Report {
    fn record(&mut self, diagnostic: Diagnostic) {
        if self.count < WARNING_LIMIT {
            warn(&diagnostic.to_string().replace(['\r', '\n'], " "));
        } else if self.finished && self.count == WARNING_LIMIT {
            warn("further desktop theme diagnostics suppressed");
        }
        self.count += 1;
        #[cfg(feature = "devtools")]
        self.status.diagnostics.push(diagnostic);
    }

    fn filter(&mut self, sheet: &mut Stylesheet, announce: bool) {
        let parsed = Rc::make_mut(&mut sheet.0);
        parsed.core_default = false;
        parsed.default_rules = Default::default();
        if announce {
            for error in std::mem::take(&mut parsed.diagnostics) {
                self.record(error);
            }
        } else {
            #[cfg(feature = "devtools")]
            self.status.diagnostics.append(&mut parsed.diagnostics);
            parsed.diagnostics.clear();
        }
        for rule in &mut parsed.rules {
            for group in rule.declarations.chunk_by(|a, b| {
                a.line == b.line && a.column == b.column && Rc::ptr_eq(&a.source, &b.source)
            }) {
                let decl = &group[0];
                if !decl.property.is_appearance() {
                    let name = if group.len() > 1 && decl.property == Property::Top {
                        "inset"
                    } else {
                        decl.property.name()
                    };
                    self.record(diagnostic(
                        decl,
                        format!("desktop themes cannot set structural property '{name}'"),
                    ));
                }
            }
            rule.declarations
                .retain(|decl| decl.property.is_appearance());
            for decl in &rule.declarations {
                if matches!(decl.value, CssValue::Raw(_) | CssValue::Deferred(_)) {
                    self.dynamic.insert(std::ptr::from_ref(decl), false);
                }
            }
        }
        parsed.rules.retain(|rule| !rule.declarations.is_empty());
    }
}

fn diagnostic(decl: &Declaration, message: String) -> Diagnostic {
    Diagnostic {
        source: decl.source.clone(),
        line: decl.line,
        column: decl.column,
        message,
    }
}
