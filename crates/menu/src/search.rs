//! The client's search trees (`net.minecraft.client.searchtree`): `SearchTree.plainText`,
//! `IdSearchTree`, `FullTextSearchTree`, as `SessionSearchTrees` builds them for the creative
//! inventory (names: tooltip lines; tags) and the recipe book.
//!
//! `SuffixArray.search(text)` binary-searches the suffixes of every string and returns the
//! elements that own a matching suffix, in the order they were added, each once. Its suffix
//! array is sorted by prefixes of length `L`, the largest power of two below the longest string,
//! and the ranks it builds do not depend on how quicksort orders ties. So for a query of at most
//! `L` characters (32 or more for the item-name trees) the result is exactly "the elements with a
//! string that contains the query", which is what this module computes. Longer queries meet
//! suffixes that are equal on their first `L` characters in quicksort's tie order; those are not
//! reproduced.

/// `String.toLowerCase(Locale.ROOT)` as the trees apply it to what they index.
pub fn lower(s: &str) -> String {
    s.to_lowercase()
}

/// `String.trim()`: strips every char up to U+0020.
fn trim(s: &str) -> &str {
    s.trim_matches(|c: char| c <= ' ')
}

/// An element's strings for one `SuffixArray` (already lowercased).
fn plain(strings: &[Vec<String>], text: &str) -> Vec<usize> {
    (0..strings.len()).filter(|&i| strings[i].iter().any(|s| s.contains(text))).collect()
}

/// `MergingUniqueIterator` over two ascending index lists.
fn merge_unique(a: &[usize], b: &[usize]) -> Vec<usize> {
    let mut out = Vec::with_capacity(a.len() + b.len());
    let (mut i, mut j) = (0, 0);
    while i < a.len() || j < b.len() {
        if j >= b.len() || (i < a.len() && a[i] < b[j]) {
            out.push(a[i]);
            i += 1;
        } else if i >= a.len() || b[j] < a[i] {
            out.push(b[j]);
            j += 1;
        } else {
            out.push(a[i]);
            i += 1;
            j += 1;
        }
    }
    out
}

/// `IntersectionIterator` over two ascending index lists.
fn intersect(a: &[usize], b: &[usize]) -> Vec<usize> {
    a.iter().copied().filter(|x| b.binary_search(x).is_ok()).collect()
}

/// `IdSearchTree` / `FullTextSearchTree` over a list of elements: each element's identifiers
/// (`namespace`, `path`) and, for a full-text tree, its names.
#[derive(Clone, Debug, Default)]
pub struct SearchTree {
    namespaces: Vec<Vec<String>>,
    paths: Vec<Vec<String>>,
    /// `None`: an `IdSearchTree` (plain text searches the paths).
    names: Option<Vec<Vec<String>>>,
}

impl SearchTree {
    /// `new IdSearchTree(idGetter, contents)`: `ids[i]` are element `i`'s identifiers
    /// (`namespace:path`).
    pub fn ids(ids: Vec<Vec<String>>) -> SearchTree {
        let mut t = SearchTree::default();
        for list in ids {
            let (mut n, mut p) = (Vec::new(), Vec::new());
            for id in list {
                let (ns, path) = id.split_once(':').unwrap_or(("minecraft", &id));
                n.push(lower(ns));
                p.push(lower(path));
            }
            t.namespaces.push(n);
            t.paths.push(p);
        }
        t
    }
    /// `new FullTextSearchTree(nameGetter, idGetter, contents)`.
    pub fn full_text(names: Vec<Vec<String>>, ids: Vec<Vec<String>>) -> SearchTree {
        let mut t = SearchTree::ids(ids);
        t.names = Some(names.into_iter().map(|l| l.iter().map(|s| lower(s)).collect()).collect());
        t
    }
    /// `search(text)`: indices of the matching elements, in `contents` order. `text` is what the
    /// screen passes (already lowercased by it).
    pub fn search(&self, text: &str) -> Vec<usize> {
        match text.find(':') {
            None => match &self.names {
                Some(names) => plain(names, text),
                None => plain(&self.paths, text),
            },
            Some(colon) => {
                let ns = trim(&text[..colon]);
                let path = trim(&text[colon + 1..]);
                let namespaces = plain(&self.namespaces, ns);
                let paths = plain(&self.paths, path);
                match &self.names {
                    // FullTextSearchTree.searchIdentifier: the path matches an id's path or a name
                    Some(names) => intersect(&namespaces, &merge_unique(&paths, &plain(names, path))),
                    None => intersect(&namespaces, &paths),
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn full_text_and_ids() {
        let t = SearchTree::full_text(
            vec![vec!["Oak Log".into()], vec!["Diamond Sword".into(), "+6 Attack Damage".into()], vec!["Stone".into()]],
            vec![vec!["minecraft:oak_log".into()], vec!["minecraft:diamond_sword".into()], vec!["minecraft:stone".into()]],
        );
        assert_eq!(t.search("o"), vec![0, 1, 2]);
        assert_eq!(t.search("attack"), vec![1]);
        assert_eq!(t.search("minecraft:sword"), vec![1]);
        assert_eq!(t.search("minecraft: log"), vec![0]);
        assert_eq!(t.search("other:stone"), Vec::<usize>::new());
        let tags = SearchTree::ids(vec![vec!["minecraft:logs".into(), "minecraft:logs_that_burn".into()], vec![], vec!["minecraft:stone_bricks".into()]]);
        assert_eq!(tags.search("logs"), vec![0]);
        assert_eq!(tags.search("minecraft:stone"), vec![2]);
    }
}
