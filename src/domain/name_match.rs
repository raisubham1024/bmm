use std::borrow::Cow;
use std::collections::HashSet;

/// How many words of a name are looked at by the "any order" match - more
/// than this is far beyond a real tag or database name.
const MAX_WORDS: usize = 10;

/// Anything longer typed than this can't sensibly be a few word-starts in a
/// row - and it keeps the any-order search cheap.
const MAX_TYPED_LETTERS: usize = 48;

/// Lowercases without allocating when there's nothing to lowercase (tag
/// names are stored lowercase, so that's nearly always).
pub fn to_lowercase_cow(text: &str) -> Cow<'_, str> {
    if text.chars().any(char::is_uppercase) {
        Cow::Owned(text.to_lowercase())
    } else {
        Cow::Borrowed(text)
    }
}

fn is_separator(c: char) -> bool {
    c.is_whitespace() || c.is_ascii_punctuation()
}

/// How well a typed fragment matches a name, for autocomplete and search -
/// lower is better, `None` is no match:
///
/// - `Some(0)`: the name starts with it ("dp" -> "dp_notes")
/// - `Some(1)`: it starts a word inside the name, after `_`, `-`, a space
///   or similar ("dp" -> "edit_dp", "net" -> "learn_networking")
/// - `Some(2)`: it appears somewhere else inside the name ("dp" -> "xdpx")
/// - `Some(3)`: its letters appear in the name in the same order *starting
///   from the name's first letter* (so "leanet" and "lework" both find
///   "learn_networking", and "dp" finds "dopamine")
/// - `Some(4)`: it is made of pieces that each start a different word of
///   the name, in **any order**, with nothing between them ("netwlear",
///   "networking learn" and "lear networking" all find "learn_networking";
///   "linmthodlear" finds "learn_linux_method"). A piece can be a whole
///   word or its first letters, optionally with letters skipped
///   ("mthod" for "method"), and has to be at least 2 letters long.
///
/// Both arguments must already be lowercase.
pub fn tag_match_rank(name_lower: &str, fragment_lower: &str) -> Option<u8> {
    if name_lower.starts_with(fragment_lower) {
        return Some(0);
    }

    let starts_a_word = name_lower.match_indices(fragment_lower).any(|(i, _)| {
        name_lower[..i]
            .chars()
            .next_back()
            .is_some_and(is_separator)
    });
    if starts_a_word {
        return Some(1);
    }

    if name_lower.contains(fragment_lower) {
        return Some(2);
    }

    if letters_in_order_from_first(name_lower, fragment_lower) {
        return Some(3);
    }

    if pieces_match_words_in_any_order(name_lower, fragment_lower) {
        return Some(4);
    }

    None
}

/// The fragment's letters all appear in the name, in order, beginning with
/// the name's own first letter.
fn letters_in_order_from_first(name: &str, fragment: &str) -> bool {
    if name.chars().next() != fragment.chars().next() {
        return false;
    }

    let mut name_chars = name.chars();

    fragment
        .chars()
        .all(|wanted| name_chars.by_ref().any(|c| c == wanted))
}

/// `piece` is the start of `word`, or `word`'s letters with some left out
/// ("mthod" for "method") - always beginning with the word's first letter.
fn piece_fits_word(piece: &[char], word: &[char]) -> bool {
    if piece.first() != word.first() {
        return false;
    }

    let mut word_chars = word.iter();

    piece
        .iter()
        .all(|wanted| word_chars.by_ref().any(|c| c == wanted))
}

/// Can the fragment be cut into pieces so that every piece fits a
/// *different* word of the name? The pieces may come in any order, and not
/// every word has to be used. Spaces and `_`/`-` typed in the fragment are
/// ignored.
fn pieces_match_words_in_any_order(name: &str, fragment: &str) -> bool {
    // cheap check before anything is allocated: what's typed has to begin
    // like one of the name's words, which rules out most names at once
    let Some(first) = fragment.chars().find(|c| !is_separator(*c)) else {
        return false;
    };
    if !name
        .split(is_separator)
        .any(|word| word.chars().next() == Some(first))
    {
        return false;
    }

    let words: Vec<Vec<char>> = name
        .split(is_separator)
        .filter(|w| !w.is_empty())
        .take(MAX_WORDS)
        .map(|w| w.chars().collect())
        .collect();
    let wanted: Vec<char> = fragment.chars().filter(|c| !is_separator(*c)).collect();

    if words.is_empty() || wanted.is_empty() || wanted.len() > MAX_TYPED_LETTERS {
        return false;
    }

    // states already known to lead nowhere: (position in the fragment,
    // which words are taken)
    let mut dead_ends: HashSet<(usize, u16)> = HashSet::new();

    fn search(
        wanted: &[char],
        words: &[Vec<char>],
        position: usize,
        taken: u16,
        dead_ends: &mut HashSet<(usize, u16)>,
    ) -> bool {
        if position == wanted.len() {
            return true;
        }

        if dead_ends.contains(&(position, taken)) {
            return false;
        }

        for (index, word) in words.iter().enumerate() {
            if taken & (1 << index) != 0 || word.first() != wanted.get(position) {
                continue;
            }

            for end in position + 1..=wanted.len() {
                let piece = &wanted[position..end];
                let is_whole_fragment = position == 0 && end == wanted.len();

                // one-letter pieces would match nearly everything - only
                // allowed when that's all that was typed
                if piece.len() < 2 && !is_whole_fragment {
                    continue;
                }

                if piece_fits_word(piece, word)
                    && search(wanted, words, end, taken | (1 << index), dead_ends)
                {
                    return true;
                }
            }
        }

        dead_ends.insert((position, taken));
        false
    }

    search(&wanted, &words, 0, 0, &mut dead_ends)
}

#[cfg(test)]
mod tests {
    use super::tag_match_rank;

    #[test]
    fn prefix_matches_rank_first() {
        assert_eq!(tag_match_rank("learn_networking", "lea"), Some(0));
        assert_eq!(tag_match_rank("learn_networking", "learn_net"), Some(0));
    }

    #[test]
    fn a_word_inside_the_name_matches() {
        // "dp" is a word of "edit_dp" - it must show up even though the
        // name doesn't start with it
        assert_eq!(tag_match_rank("edit_dp", "dp"), Some(1));
        assert_eq!(tag_match_rank("learn_networking", "net"), Some(1));
        assert_eq!(tag_match_rank("video-editing", "edit"), Some(1));
    }

    #[test]
    fn text_in_the_middle_of_a_word_still_matches_but_ranks_lower() {
        assert_eq!(tag_match_rank("xdpx", "dp"), Some(2));
        assert_eq!(tag_match_rank("learn_networking", "work"), Some(2));
    }

    #[test]
    fn letters_further_along_in_order_also_match() {
        assert_eq!(tag_match_rank("learn_networking", "leanet"), Some(3));
        assert_eq!(tag_match_rank("learn_networking", "lework"), Some(3));
        assert_eq!(tag_match_rank("learn_networking", "learking"), Some(3));
        assert_eq!(tag_match_rank("learn_networking", "leaworking"), Some(3));
        // "dp" finds "dopamine" too
        assert_eq!(tag_match_rank("dopamine", "dp"), Some(3));
    }

    #[test]
    fn scattered_letters_must_start_with_the_same_letter_and_keep_order() {
        assert_eq!(tag_match_rank("learn_networking", "lwn"), Some(3));
        assert_eq!(tag_match_rank("learn_networking", "lnaer"), None);
        assert_eq!(tag_match_rank("learn_networking", "leaz"), None);
        assert_eq!(tag_match_rank("learn_networking", "x"), None);
        assert_eq!(tag_match_rank("learn_networking", "ek"), None);
    }

    #[test]
    fn closer_matches_rank_better() {
        let rank = |name: &str| tag_match_rank(name, "dp");

        assert!(rank("dp_notes") < rank("edit_dp"));
        assert!(rank("edit_dp") < rank("xdpx"));
        assert!(rank("xdpx") < rank("dopamine"));
    }

    //-------------------//
    //  ANY-ORDER MATCH  //
    //-------------------//

    #[test]
    fn words_can_be_typed_in_the_wrong_order() {
        assert_eq!(
            tag_match_rank("learn_networking", "networking learn"),
            Some(4)
        );
        assert_eq!(
            tag_match_rank("learn_networking", "networkinglearn"),
            Some(4)
        );
        assert_eq!(
            tag_match_rank("learn_networking", "networking_learn"),
            Some(4)
        );
    }

    #[test]
    fn the_start_of_each_word_is_enough_in_any_order() {
        assert_eq!(tag_match_rank("learn_networking", "netwlear"), Some(4));
        assert_eq!(
            tag_match_rank("learn_networking", "lear networking"),
            Some(4)
        );
        assert_eq!(tag_match_rank("learn_networking", "netw learn"), Some(4));
    }

    #[test]
    fn three_words_in_any_order_without_separators() {
        let name = "learn_linux_method";

        assert_eq!(tag_match_rank(name, "methodlinuxlearn"), Some(4));
        assert_eq!(tag_match_rank(name, "linuxmethodlearn"), Some(4));
        assert_eq!(tag_match_rank(name, "methodlearnlinux"), Some(4));
    }

    #[test]
    fn letters_may_be_left_out_of_each_piece() {
        let name = "learn_linux_method";

        assert_eq!(tag_match_rank(name, "linmthodlear"), Some(4));
        assert_eq!(tag_match_rank(name, "mthdlnxlrn"), Some(4));
    }

    #[test]
    fn a_word_can_be_left_out() {
        // only two of the three words typed, wrong way round
        assert_eq!(tag_match_rank("learn_linux_method", "methodlearn"), Some(4));
    }

    #[test]
    fn pieces_need_different_words_and_real_content() {
        // "learn" can't be used twice
        assert_eq!(tag_match_rank("learn_linux", "learnlearn"), None);
        // letters that start no word of the name
        assert_eq!(tag_match_rank("learn_linux_method", "methodzzz"), None);
        assert_eq!(tag_match_rank("learn_linux_method", "xlinux"), None);
        // single letters are no pieces: "m"+"l"+"n" would match anything
        assert_eq!(tag_match_rank("learn_linux_method", "mln"), None);
        // order inside one piece still matters
        assert_eq!(tag_match_rank("learn_linux_method", "dohtemlinux"), None);
    }

    #[test]
    fn any_order_match_ranks_below_the_ordered_ones() {
        let rank = |name: &str| tag_match_rank(name, "netwlear");

        assert_eq!(rank("learn_networking"), Some(4));
        assert!(rank("netw_lear") < rank("learn_networking"));
    }

    #[test]
    fn database_names_match_the_same_way() {
        // "le" + "data" typed together finds learn_database.db
        assert_eq!(tag_match_rank("learn_database.db", "ledata"), Some(3));
        // a word of the name works too
        assert_eq!(tag_match_rank("learn_database.db", "data"), Some(1));
        // ... and in any order
        assert_eq!(tag_match_rank("learn_database.db", "dbdatalearn"), Some(4));
    }

    #[test]
    fn absurdly_long_input_is_just_not_matched_in_any_order() {
        let typed = "learn".repeat(20);

        assert_eq!(tag_match_rank("learn_networking", &typed), None);
    }

    #[test]
    fn lowercasing_only_allocates_when_needed() {
        use super::to_lowercase_cow;
        use std::borrow::Cow;

        assert!(matches!(to_lowercase_cow("already_lower"), Cow::Borrowed(_)));
        assert_eq!(to_lowercase_cow("MiXed"), "mixed");
    }

    #[test]
    fn works_with_emoji_and_other_scripts() {
        assert_eq!(tag_match_rank("🔥cool_stuff", "🔥st"), Some(3));
        assert_eq!(tag_match_rank("सुरक्षा", "सक"), Some(3));
        assert_eq!(tag_match_rank("🔥cool_stuff", "stuff"), Some(1));
        assert_eq!(tag_match_rank("सुरक्षा_ज्ञान", "ज्ञानसुरक्षा"), Some(4));
    }
}
