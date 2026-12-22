//! Every problem an upgrade check finds in one store, as one error text.

/// The most problems one error text spells out.
const SPELLED_OUT: usize = 20;

/// The problems of one check, in the order they were found.
#[derive(Debug, Default)]
pub struct Problems {
    listed: Vec<String>,
    total: usize,
}

impl Problems {
    pub fn add(&mut self, problem: String) {
        self.total += 1;
        if self.listed.len() < SPELLED_OUT {
            self.listed.push(problem);
        }
    }

    /// Keep the problem of `result`, if it has one, and go on.
    pub fn note(&mut self, result: Result<(), String>) {
        if let Err(problem) = result {
            self.add(problem);
        }
    }

    /// `Ok` without a problem; otherwise all of them, the ones past the limit as a count.
    pub fn into_result(self) -> Result<(), String> {
        if self.total == 0 {
            return Ok(());
        }
        let listed = self.listed.join("; ");
        Err(match self.total - self.listed.len() {
            0 => listed,
            hidden => format!("{listed}; and {hidden} more"),
        })
    }
}
