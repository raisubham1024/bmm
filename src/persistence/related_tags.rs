use super::DBError;
use sqlx::{Pool, Sqlite};
use std::collections::HashMap;

/// A tag connected to another one - directly (they sit together on a
/// bookmark) or through other tags.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RelatedTag {
    pub name: String,
    /// 0 = the tag itself, 1 = used together with it on some bookmark,
    /// 2 = used together with one of those, and so on.
    pub hops: usize,
    /// How many bookmarks have this tag.
    pub num_bookmarks: i64,
}

/// Which tags go together on which bookmarks, for one database - just
/// enough to work out how tags are connected, kept compact (tags are
/// numbers, their names listed once) so it stays quick on big databases.
#[derive(Debug, Default)]
pub struct TagLinks {
    names: Vec<String>,
    /// For every bookmark that has tags: indexes into `names`.
    bookmarks: Vec<Vec<u32>>,
}

impl TagLinks {
    /// Builds the links from the tag names of each bookmark.
    #[cfg(test)]
    pub fn from_tag_sets(tag_sets: &[Vec<String>]) -> Self {
        let mut index: HashMap<&str, u32> = HashMap::new();
        let mut names: Vec<String> = Vec::new();
        let mut bookmarks: Vec<Vec<u32>> = Vec::new();

        for tags in tag_sets {
            let ids = tags
                .iter()
                .map(|tag| {
                    *index.entry(tag.as_str()).or_insert_with(|| {
                        names.push(tag.clone());
                        (names.len() - 1) as u32
                    })
                })
                .collect();
            bookmarks.push(ids);
        }

        Self { names, bookmarks }
    }
}

/// Reads the tag links of a database: two plain scans (the tags, and which
/// tag is on which bookmark) with no joins or per-row text.
pub async fn get_tag_links(pool: &Pool<Sqlite>) -> Result<TagLinks, DBError> {
    let tags: Vec<(i64, String)> = sqlx::query_as("SELECT id, name FROM tags")
        .fetch_all(pool)
        .await
        .map_err(|e| DBError::CouldntExecuteQuery("get tags for links".into(), e))?;

    let mut names: Vec<String> = Vec::with_capacity(tags.len());
    let mut index_of: HashMap<i64, u32> = HashMap::with_capacity(tags.len());
    for (id, name) in tags {
        index_of.insert(id, names.len() as u32);
        names.push(name);
    }

    let rows: Vec<(i64, i64)> = sqlx::query_as(
        "SELECT bookmark_id, tag_id FROM bookmark_tags ORDER BY bookmark_id",
    )
    .fetch_all(pool)
    .await
    .map_err(|e| DBError::CouldntExecuteQuery("get bookmark tag links".into(), e))?;

    // rows come grouped by bookmark: start a new group when the id changes
    let mut bookmarks: Vec<Vec<u32>> = Vec::new();
    let mut current: Option<i64> = None;
    for (bookmark_id, tag_id) in rows {
        let Some(&tag) = index_of.get(&tag_id) else {
            continue;
        };

        if current != Some(bookmark_id) {
            current = Some(bookmark_id);
            bookmarks.push(Vec::new());
        }
        if let Some(group) = bookmarks.last_mut() {
            group.push(tag);
        }
    }

    Ok(TagLinks { names, bookmarks })
}

/// Finds every tag connected to `origin`, given the links of any number of
/// databases (tags are matched by name across them).
///
/// Two tags are connected when some bookmark has both. The result follows
/// those connections as far as they go: the tag itself, then the tags used
/// together with it, then the tags used together with those, and so on.
/// Sorted nearest first, then by name. Empty if no bookmark has `origin`.
///
/// Walks tag -> bookmarks -> tags, looking at each bookmark once, so the
/// time grows with the number of tag-on-bookmark entries, however many tags
/// a bookmark has.
pub fn find_related_tags(origin: &str, databases: &[TagLinks]) -> Vec<RelatedTag> {
    // one number per tag name across all databases
    let mut ids: HashMap<&str, u32> = HashMap::new();
    let mut names: Vec<&str> = Vec::new();
    // every bookmark of every database, as global tag numbers (unique each)
    let mut bookmarks: Vec<Vec<u32>> = Vec::new();

    for db in databases {
        let global: Vec<u32> = db
            .names
            .iter()
            .map(|name| {
                *ids.entry(name.as_str()).or_insert_with(|| {
                    names.push(name.as_str());
                    (names.len() - 1) as u32
                })
            })
            .collect();

        for local in &db.bookmarks {
            let mut tags: Vec<u32> = local
                .iter()
                .filter_map(|t| global.get(*t as usize).copied())
                .collect();
            tags.sort_unstable();
            tags.dedup();
            bookmarks.push(tags);
        }
    }

    let Some(&start) = ids.get(origin) else {
        return vec![];
    };

    // which bookmarks each tag is on
    let mut bookmarks_of: Vec<Vec<u32>> = vec![Vec::new(); names.len()];
    for (bookmark, tags) in bookmarks.iter().enumerate() {
        for tag in tags {
            bookmarks_of[*tag as usize].push(bookmark as u32);
        }
    }

    if bookmarks_of[start as usize].is_empty() {
        return vec![];
    }

    let mut hops: Vec<Option<usize>> = vec![None; names.len()];
    let mut seen_bookmark: Vec<bool> = vec![false; bookmarks.len()];
    let mut queue: std::collections::VecDeque<u32> = std::collections::VecDeque::new();

    hops[start as usize] = Some(0);
    queue.push_back(start);

    while let Some(tag) = queue.pop_front() {
        let next_hops = hops[tag as usize].unwrap_or(0) + 1;

        for &bookmark in &bookmarks_of[tag as usize] {
            if std::mem::replace(&mut seen_bookmark[bookmark as usize], true) {
                continue;
            }

            for &other in &bookmarks[bookmark as usize] {
                if hops[other as usize].is_none() {
                    hops[other as usize] = Some(next_hops);
                    queue.push_back(other);
                }
            }
        }
    }

    let mut related: Vec<RelatedTag> = hops
        .iter()
        .enumerate()
        .filter_map(|(tag, hops)| {
            hops.map(|hops| RelatedTag {
                name: names[tag].to_string(),
                hops,
                num_bookmarks: bookmarks_of[tag].len() as i64,
            })
        })
        .collect();
    related.sort_by(|a, b| a.hops.cmp(&b.hops).then_with(|| a.name.cmp(&b.name)));

    related
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::{DraftBookmark, PotentialBookmark};
    use crate::persistence::test_fixtures::DBPoolFixture;
    use crate::persistence::{SaveBookmarkOptions, create_or_update_bookmark};
    use std::time::{SystemTime, UNIX_EPOCH};

    fn related_of(origin: &str, raw: &[&[&str]]) -> Vec<RelatedTag> {
        let sets: Vec<Vec<String>> = raw
            .iter()
            .map(|tags| tags.iter().map(|t| t.to_string()).collect())
            .collect();

        find_related_tags(origin, &[TagLinks::from_tag_sets(&sets)])
    }

    fn summary(related: &[RelatedTag]) -> Vec<(&str, usize, i64)> {
        related
            .iter()
            .map(|r| (r.name.as_str(), r.hops, r.num_bookmarks))
            .collect()
    }

    #[test]
    fn follows_connections_through_other_tags() {
        // cyber - hacking - ctf - writeups, and an unrelated cooking - pasta
        let related = related_of(
            "cyber",
            &[
                &["cyber", "hacking"],
                &["hacking", "ctf"],
                &["ctf", "writeups"],
                &["cooking", "pasta"],
            ],
        );

        assert_eq!(
            summary(&related),
            [
                ("cyber", 0, 1),
                ("hacking", 1, 2),
                ("ctf", 2, 2),
                ("writeups", 3, 1),
            ]
        );
    }

    #[test]
    fn counts_bookmarks_and_sorts_nearest_first_then_by_name() {
        let related = related_of(
            "cyber",
            &[
                &["cyber", "zeta", "alpha"],
                &["cyber", "alpha"],
                &["alpha", "deep"],
            ],
        );

        assert_eq!(
            summary(&related),
            [
                ("cyber", 0, 2),
                ("alpha", 1, 3),
                ("zeta", 1, 1),
                ("deep", 2, 1),
            ]
        );
    }

    #[test]
    fn a_tag_that_is_never_used_with_others_only_lists_itself() {
        let related = related_of("solo", &[&["solo"], &["a", "b"]]);

        assert_eq!(summary(&related), [("solo", 0, 1)]);
    }

    #[test]
    fn an_unknown_tag_has_nothing_related() {
        assert!(related_of("nope", &[&["a", "b"]]).is_empty());
    }

    #[test]
    fn duplicate_names_on_one_bookmark_count_once() {
        let related = related_of("a", &[&["a", "a", "b"]]);

        assert_eq!(summary(&related), [("a", 0, 1), ("b", 1, 1)]);
    }

    #[test]
    fn a_tag_with_no_bookmarks_has_nothing_related() {
        // known by name, but on no bookmark
        let links = TagLinks {
            names: vec!["lonely".to_string()],
            bookmarks: vec![],
        };

        assert!(find_related_tags("lonely", &[links]).is_empty());
    }

    #[test]
    fn databases_are_joined_by_tag_name() {
        // "cyber" goes with "hacking" in one database, and "hacking" with
        // "ctf" in another - so ctf is two steps from cyber
        let first = TagLinks::from_tag_sets(&[vec!["cyber".into(), "hacking".into()]]);
        let second = TagLinks::from_tag_sets(&[
            vec!["ctf".into(), "hacking".into()],
            vec!["hacking".into()],
        ]);

        let related = find_related_tags("cyber", &[first, second]);

        assert_eq!(
            summary(&related),
            [("cyber", 0, 1), ("hacking", 1, 3), ("ctf", 2, 1)]
        );
    }

    #[test]
    fn a_bookmark_with_many_tags_connects_them_all_in_one_step() {
        let many: Vec<String> = (0..200).map(|i| format!("t{i}")).collect();
        let links = TagLinks::from_tag_sets(&[many]);

        let related = find_related_tags("t0", &[links]);

        assert_eq!(related.len(), 200);
        assert!(related.iter().skip(1).all(|r| r.hops == 1));
    }

    #[tokio::test]
    async fn reads_the_links_of_a_database() {
        // GIVEN
        let fixture = DBPoolFixture::new().await;
        let pool = &fixture.pool;
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs() as i64;

        for (uri, tags) in [
            ("https://example.com/1", vec!["cyber", "hacking"]),
            ("https://example.com/2", vec!["hacking", "ctf"]),
            ("https://example.com/3", vec![]),
        ] {
            let draft = DraftBookmark::try_from(PotentialBookmark::from((uri, None, &tags)))
                .expect("draft bookmark should be initialized");
            create_or_update_bookmark(pool, &draft, now, SaveBookmarkOptions::default())
                .await
                .expect("bookmark should be saved");
        }

        // WHEN
        let links = get_tag_links(pool).await.unwrap();
        let related = find_related_tags("cyber", &[links]);

        // THEN (the bookmark without tags plays no part)
        assert_eq!(
            summary(&related),
            [("cyber", 0, 1), ("hacking", 1, 2), ("ctf", 2, 1)]
        );
    }
}
