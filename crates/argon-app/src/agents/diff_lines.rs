use std::collections::{HashMap, HashSet};

use argon_core::{Hunk, Side};

use crate::review::patch_order;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DiffLines {
    files: HashMap<String, HashSet<(u32, Side)>>,
}

impl DiffLines {
    pub fn from_hunks<'a>(files: impl IntoIterator<Item = (&'a str, &'a [Hunk])>) -> Self {
        let files = files
            .into_iter()
            .map(|(path, hunks)| (path.to_owned(), patch_order(hunks).into_keys().collect()))
            .collect();
        Self { files }
    }

    pub fn contains(&self, path: &str, line: u32, side: Side) -> bool {
        self.files
            .get(path)
            .is_some_and(|lines| lines.contains(&(line, side)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PATCH: &str = "@@ -10,3 +10,4 @@ fn a() {\n ctx\n-old\n+new\n+more\n ctx2\n";

    #[test]
    fn lines_inside_hunks_on_the_right_side_are_commentable() {
        let hunks = argon_core::parse_patch(PATCH).unwrap();
        let lines = DiffLines::from_hunks([("src/a.rs", hunks.as_slice()), ("bin.png", &[])]);
        assert!(lines.contains("src/a.rs", 11, Side::Right));
        assert!(lines.contains("src/a.rs", 11, Side::Left));
        assert!(lines.contains("src/a.rs", 10, Side::Right));
        assert!(!lines.contains("src/a.rs", 40, Side::Right));
        assert!(!lines.contains("src/a.rs", 13, Side::Left));
        assert!(!lines.contains("bin.png", 1, Side::Right));
        assert!(!lines.contains("src/missing.rs", 11, Side::Right));
    }
}
