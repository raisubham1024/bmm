# TUI search and related tags

This guide documents bmm's interactive search behavior, including the loose tag-name matching available in the terminal user interface (TUI). The loose matching described here applies to TUI searches, tag filtering, and tag suggestions; the CLI's `bmm search` command continues to use its documented command-line search behavior.

## Search bookmarks

From the bookmark list, press `s` and type a query. Results update as you type. Press `Enter` to apply the search or `Esc` to cancel it. By default, search checks bookmark URLs, titles/descriptions, and tags. Press `Alt+s` to choose a narrower scope:

| Scope | Fields searched |
| --- | --- |
| Everything | URL, title/description, and tags |
| URL | Bookmark URLs only |
| Description | Bookmark titles/descriptions only |
| Tags | Tag names only |

In the Everything, URL, and Description scopes, the ordinary search behavior applies: all search terms must match within the selected scope. The TUI's tag-aware loose matching adds results in the Everything and Tags scopes as described below. URL and Description searches do not match tag names.

Press `z` from the bookmark list to search across local databases. It uses the same search scopes and loose tag matching. The currently active database is included even when it was opened using `--db-path` outside bmm's normal database directory.

## Loose matching for tag names

Tag matching is case-insensitive. In the Tags search scope, as well as in tag-list filtering and tag autocomplete, a typed fragment can match a tag even when it is not an exact substring. Matches are ranked from closest to loosest, so the most direct results appear first:

| Match | Example |
| --- | --- |
| Starts with the typed text | `dp` → `dp_notes` |
| Starts a word within the name | `net` → `learn_networking`; `dp` → `edit_dp` |
| Contains the text elsewhere | `work` → `learn_networking` |
| Letters appear in order, starting at the name's first character | `leanet` → `learn_networking`; `dp` → `dopamine` |
| Pieces match different words in any order | `netwlear` or `networking learn` → `learn_networking` |

For the last, most flexible match, words can be typed in any order, with or without separators. Each piece must start with a different word in the tag; letters inside a piece must remain in their original order, but some letters may be skipped. For example, `linmthodlear` finds `learn_linux_method`, and `methodlinuxlearn` also finds it. A typed word can be abbreviated (`netw` for `networking`), but one-letter pieces are not used to avoid overly broad matches.

In the Everything scope, bmm adds only these any-order matches to ordinary results, so the broader matching does not make normal searches unexpectedly noisy. In the Tags scope, all loose match types are included. Results already found by the ordinary search are not repeated. Tag matching never changes URL-only or Description-only searches.

### Tag suggestions

While typing tags in an add/edit form, search field, or tag rename input, bmm offers matching saved tags. Suggestions are ordered with stronger matches first. In the bookmark add/edit Tags field:

- Press `Up`/`Down` to choose a suggestion and `Enter` to insert it.
- Press `Esc` to hide the suggestions.
- Press `Alt+z` to show all saved tags, not only matches.
- Press `Alt+t` to include tags from other local databases in the suggestions; press it again to return to the active database.

Suggestions are conveniences only: `Alt+t` changes the suggestion pool, not the database where a bookmark is saved.

## Explore related tags

Related tags show how tags are connected by appearing together on bookmarks across local databases. To open this view, first choose a tag from the Tags list with `Enter` to show its bookmarks, then press `Ctrl+T` on that bookmark list.

The view lists the origin tag and tags connected through co-tagged bookmarks. Tags used together with the origin are one step away; tags connected through those tags are farther away. Nearest tags appear first, with names sorted alphabetically at the same distance. The bookmark count is shown for each tag. Press `Enter` on a related tag to view its bookmarks and continue exploring with `Ctrl+T`. Press `Esc` to return to the bookmarks for the original tag.

Related-tag exploration reads the local databases bmm can find. If a database cannot be read, bmm reports which databases had errors; results from readable databases may still be shown.

## Examples

Suppose a bookmark has the tag `learn_linux_method`:

```text
TUI Tags search: methodlinuxlearn  → matches learn_linux_method
TUI Tags search: linmthodlear      → matches learn_linux_method
TUI Everything search: methodlinuxlearn → also finds the bookmark
TUI URL search: methodlinuxlearn   → does not match the tag
```

For the complete key reference, use `?` inside the TUI. The main [README](README.md) contains installation instructions and the general CLI reference.
