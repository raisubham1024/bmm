use super::commands::Command;
use super::common::*;
use super::db_order::AltNumber;
use super::message::{Message, UrlsOpenedResult};
use super::model::*;
use crate::persistence::{SearchScope, SearchTerms};
use crate::self_update::UpdateOutcome;

/// Messages that move to a different main view - Esc walks back through
/// these, so the view being left is remembered first.
fn is_forward_navigation(msg: &Message) -> bool {
    matches!(
        msg,
        Message::ShowAllBookmarks
            | Message::ShowStarred
            | Message::ShowGlobalSearch
            | Message::ToggleNoteSearch
            | Message::ShowDatabaseList
            | Message::ShowFolders
            | Message::ShowGlobalTagsList
            | Message::ShowBookmarksForTag
            | Message::ShowView(ActivePane::TagsList)
            | Message::ShowView(ActivePane::Help)
            | Message::ShowView(ActivePane::SearchInput)
    )
}

pub fn update(model: &mut Model, msg: Message) -> Vec<Command> {
    if is_forward_navigation(&msg) {
        // a running link check belongs to the list it was started from
        model.cancel_link_check();
    }

    if !model.skip_nav_push && is_forward_navigation(&msg) {
        let pane = model.active_pane;
        model.push_nav_snapshot(pane);
    }

    let mut cmds = Vec::new();
    match msg {
        Message::RequestBackupDatabases => {
            cmds.push(Command::BackupDatabases);
        }
        Message::DatabasesBackedUp(result) => match result {
            Ok((count, dest)) => {
                let msg = if count == 1 {
                    format!("backed up 1 database to {}", dest.display())
                } else {
                    format!("backed up {count} databases to {}", dest.display())
                };
                model.user_message = Some(UserMessage::info(&msg).with_frames_left(4));
            }
            Err(e) => {
                model.user_message = Some(UserMessage::error(&format!("backup failed: {e}")));
            }
        },
        Message::RequestRestoreDatabases => {
            cmds.push(Command::RestoreDatabases);
        }
        Message::DatabasesRestored(result) => match result {
            Ok((count, src)) => {
                let msg = if count == 1 {
                    format!(
                        "restored 1 database from {} - restart bmm to fully pick it up",
                        src.display()
                    )
                } else {
                    format!(
                        "restored {count} databases from {} - restart bmm to fully pick them up",
                        src.display()
                    )
                };
                model.user_message = Some(UserMessage::info(&msg).with_frames_left(6));
            }
            Err(e) => {
                model.user_message = Some(UserMessage::error(&format!("restore failed: {e}")));
            }
        },
        Message::RequestCheckForUpdate => {
            model.user_message =
                Some(UserMessage::info("checking for updates...").with_frames_left(1));
            cmds.push(Command::CheckForUpdate);
        }
        Message::UpdateCheckFinished(result) => match result {
            Ok(UpdateOutcome::NothingToUpdate) => {
                model.user_message = Some(
                    UserMessage::info("no \"bmm\" binary found on PATH to update")
                        .with_frames_left(4),
                );
            }
            Ok(UpdateOutcome::UpToDate) => {
                model.user_message =
                    Some(UserMessage::info("Already up to date").with_frames_left(3));
            }
            Ok(UpdateOutcome::Updated { locations }) => {
                let msg = if locations.len() == 1 {
                    format!(
                        "Update available - updated bmm at {}",
                        locations[0].display()
                    )
                } else {
                    format!(
                        "Update available - updated bmm at {} locations",
                        locations.len()
                    )
                };
                model.user_message = Some(UserMessage::info(&msg).with_frames_left(6));
            }
            Err(e) => {
                model.user_message =
                    Some(UserMessage::error(&format!("update check failed: {e}")));
            }
        },
        Message::RequestFetchDescription => {
            let uri = model.edit_uri_input.value().trim().to_string();
            if uri.is_empty() {
                model.user_message =
                    Some(UserMessage::error("can't fetch a description: URL is empty"));
            } else if model.fetching_description {
                // a fetch is already in flight; ignore repeated presses
            } else {
                model.fetching_description = true;
                model.user_message =
                    Some(UserMessage::info("fetching description...").with_frames_left(1));
                cmds.push(Command::FetchDescription(uri));
            }
        }
        Message::DescriptionFetched(result) => {
            model.fetching_description = false;
            match result {
                Ok(Some(description)) => {
                    model.edit_title_input = tui_input::Input::new(description);
                    model.user_message =
                        Some(UserMessage::info("description fetched!").with_frames_left(2));
                }
                Ok(None) => {
                    // No description found - stay quiet rather than
                    // falling back to the title or showing a message,
                    // matching `bmm fetch`'s behavior on the CLI side.
                    model.user_message = None;
                }
                Err(e) => {
                    model.user_message =
                        Some(UserMessage::error(&format!("couldn't fetch description: {e}")));
                }
            }
        }
        Message::GoToNextListItem => model.select_next_list_item(),
        Message::GoToPreviousListItem => model.select_previous_list_item(),
        Message::OpenInBrowser => {
            if let Some(c) = model.get_cmd_to_open_selection_in_browser(false) {
                cmds.push(c)
            }
        }
        Message::OpenInBrowserIncognito => {
            if let Some(c) = model.get_cmd_to_open_selection_in_browser(true) {
                cmds.push(c)
            }
        }
        Message::RequestOpenAllInBrowser => {
            if let Some(c) = model.request_open_all_in_browser(false) {
                cmds.push(c);
            }
        }
        Message::RequestOpenAllInBrowserIncognito => {
            if let Some(c) = model.request_open_all_in_browser(true) {
                cmds.push(c);
            }
        }
        Message::UrlsOpenedInBrowser(result) => match result {
            UrlsOpenedResult::Failure(e) => {
                model.user_message =
                    Some(UserMessage::error(&format!("urls couldn't be opened: {e}")));
            }
            UrlsOpenedResult::Success => {}
        },
        Message::GoBackOrQuit => {
            if let Some(c) = model.go_back_or_quit() {
                cmds.push(c);
            }
        }
        Message::ToggleModeSwitcher => {
            if model.active_pane == ActivePane::ModeSwitcher {
                model.active_pane = model.pane_before_mode_switch;
            } else {
                model.open_mode_switcher();
            }
        }
        Message::ConfirmModeSelection => {
            let selected_mode = model
                .mode_switcher_state
                .selected()
                .and_then(|i| ModeOption::ALL.get(i).copied());

            // Go back to a "normal" pane before dispatching the chosen
            // mode's message, same as if the user had pressed Esc/q then
            // that mode's own shortcut key - this keeps every mode's
            // transition logic exactly as it already was (nothing here is
            // mode-switcher-specific), and avoids `show_view`'s "coming
            // from Help" special case misfiring for a pane that isn't
            // actually Help.
            // remember the view the mode switcher was opened from, since
            // the pane is reset just below
            let origin_pane = model.pane_before_mode_switch;
            model.active_pane = ActivePane::List;

            if let Some(mode) = selected_mode {
                let message = mode.into_message();
                if is_forward_navigation(&message) {
                    model.push_nav_snapshot(origin_pane);
                }
                model.skip_nav_push = true;
                let follow_up_cmds = update(model, message);
                model.skip_nav_push = false;
                cmds.extend(follow_up_cmds);
            }
        }
        Message::SelectModeByNumber(index) => {
            // Move the highlight onto the chosen mode first, then reuse
            // `ConfirmModeSelection`'s own logic to open it - keeps this a
            // one-line "select + confirm" shortcut instead of a second copy
            // of the open-mode logic.
            model.mode_switcher_state.select(Some(index));
            let follow_up_cmds = update(model, Message::ConfirmModeSelection);
            cmds.extend(follow_up_cmds);
        }
        Message::ShowSearchScopePicker => {
            model.open_search_scope_picker();
        }
        Message::ConfirmSearchScopeSelection => {
            cmds.extend(model.confirm_search_scope_selection());
        }
        Message::SelectSearchScopeByNumber(index) => {
            // Same "select + confirm" shortcut as `SelectModeByNumber`.
            model.scope_picker_state.select(Some(index));
            cmds.extend(model.confirm_search_scope_selection());
        }
        Message::SearchTagSuggestionNext => model.search_tag_suggestion_next(),
        Message::SearchTagSuggestionPrev => model.search_tag_suggestion_previous(),
        Message::AcceptSearchTagSuggestion => {
            model.accept_selected_search_tag_suggestion();
            if let Some(c) = model.live_search_command() {
                cmds.push(c);
            }
        }
        Message::DismissSearchTagSuggestions => model.dismiss_search_tag_suggestions(),
        Message::ShowAllBookmarks => {
            // This is what the mode switcher's 1st option ("all
            // bookmarks") sends. It's made to match exactly what pressing
            // Enter on a blank query does in the default search mode
            // (`SubmitSearch`'s empty-query branch below) - same resets,
            // same target pane, same command - so both paths land in the
            // identical state instead of drifting apart (e.g. a leftover
            // note-search flag or stale search box text).
            model.global_search_mode = false;
            model.note_search_mode = false;
            model.search_scope = SearchScope::All;
            model.dismiss_search_tag_suggestions();
            model.initial = false;
            model.search_input.reset();
            model.active_pane = ActivePane::List;
            cmds.push(Command::FetchAllBookmarks);
        }
        Message::ShowView(view) => {
            if let Some(c) = model.show_view(view) {
                cmds.push(c);
            }
        }
        Message::GoToFirstListItem => model.select_first_list_item(),
        Message::GoToLastListItem => model.select_last_list_item(),
        Message::SearchFinished(result) => match result {
            Ok(bookmarks) => {
                model.showing_starred = false;
                model.initial = false;
                if bookmarks.is_empty() {
                    model.user_message = Some(UserMessage::info("no bookmarks found for query"));
                    model.bookmark_items = BookmarkItems::default();
                } else {
                    let bookmarks_len = bookmarks.len();
                    if let Some(current_index) = model.bookmark_items.state.selected() {
                        if current_index < bookmarks_len {
                            model.bookmark_items = BookmarkItems::from((bookmarks, current_index));
                        } else {
                            model.bookmark_items =
                                BookmarkItems::from((bookmarks, bookmarks_len - 1));
                        }
                    } else {
                        model.bookmark_items = BookmarkItems::from(bookmarks);
                    }
                }
                model.sync_starred_markers();
            }
            Err(e) => model.user_message = Some(UserMessage::error(&format!("{e}"))),
        },
        Message::AllBookmarksFetched(result) => match result {
            Ok(bookmarks) => {
                model.showing_starred = false;
                model.initial = false;
                if bookmarks.is_empty() {
                    model.user_message = Some(UserMessage::info("no bookmarks saved yet"));
                    model.bookmark_items = BookmarkItems::default();
                } else {
                    model.bookmark_items = BookmarkItems::from(bookmarks);
                }
                model.sync_starred_markers();
            }
            Err(e) => model.user_message = Some(UserMessage::error(&format!("{e}"))),
        },
        Message::TagsFetched(result) => match result {
            Ok(t) => {
                // Just refreshes the data - navigating *to* the Tags List
                // view (when that's actually wanted) already happens
                // synchronously wherever `Command::FetchTags` gets fired
                // for that reason (`Model::show_view`, or bmm's initial
                // context at startup). This fetch also now runs in other
                // situations - at startup regardless of mode, and when
                // opening the add/edit bookmark screen, both just to keep
                // tag-name suggestions current - so it must never itself
                // change which pane is showing, or it'd yank the user
                // out of whatever they were doing the moment it finishes.
                model.set_all_tag_items(t);
            }
            Err(e) => model.user_message = Some(UserMessage::error(&format!("{e}"))),
        },
        Message::SearchInputGotEvent(event) => {
            handle_input_event(&mut model.search_input, &event);
            // Switch off the "initial" banner screen as soon as the user
            // starts typing, so the live results list is actually visible
            // underneath the search box (the banner screen doesn't render
            // the list at all).
            model.initial = false;
            model.recompute_search_tag_suggestions();
            if let Some(c) = model.live_search_command() {
                cmds.push(c);
            }
        }
        Message::TagSearchInputGotEvent(event) => {
            handle_input_event(&mut model.tag_search_input, &event);
            model.filter_tags();
        }
        Message::SubmitTagSearch => {
            model.confirm_tag_search();
        }
        Message::CancelTagSearch => {
            model.cancel_tag_search();
        }
        Message::SubmitSearch => {
            let search_query = model.search_input.value().to_string();
            let is_global = model.global_search_mode;
            let is_note_search = model.note_search_mode;
            let scope = model.search_scope;
            model.global_search_mode = false;
            model.note_search_mode = false;
            model.search_scope = SearchScope::All;
            model.dismiss_search_tag_suggestions();

            if search_query.trim().is_empty() {
                if is_global {
                    cmds.push(Command::GlobalSearch(None, scope));
                } else if is_note_search {
                    cmds.push(Command::SearchNotes(None));
                } else {
                    cmds.push(Command::FetchAllBookmarks);
                }
                if model.initial {
                    model.initial = false;
                }
                model.search_input.reset();
                model.active_pane = ActivePane::List;
            } else {
                match SearchTerms::try_from(search_query.as_str()) {
                    Ok(search_terms) => {
                        if is_global {
                            cmds.push(Command::GlobalSearch(Some(search_terms), scope));
                        } else if is_note_search {
                            cmds.push(Command::SearchNotes(Some(search_terms)));
                        } else {
                            cmds.push(Command::SearchBookmarks(search_terms, scope));
                        }
                        if model.initial {
                            model.initial = false;
                        }
                        model.search_results_from_home = model.nav_history.is_empty();
                        model.search_input.reset();
                        model.active_pane = ActivePane::List;
                    }
                    Err(e) => model.user_message = Some(UserMessage::error(&format!("{e}"))),
                }
            }
        }
        Message::TerminalResize(width, height) => {
            model.terminal_dimensions = TerminalDimensions { width, height };
            model.terminal_too_small =
                !(width >= MIN_TERMINAL_WIDTH && height >= MIN_TERMINAL_HEIGHT);
        }
        Message::ShowBookmarksForTag => {
            if let Some(current_tag_index) = model.tag_items.state.selected()
                && let Some(selected_tag) = model.tag_items.items.get(current_tag_index)
            {
                model.pending_bookmark_tag = Some(selected_tag.name.clone());
                if model.global_tags_mode {
                    cmds.push(Command::FetchBookmarksForTagAcrossDatabases(
                        selected_tag.name.to_string(),
                    ));
                } else {
                    cmds.push(Command::FetchBookmarksForTag(selected_tag.name.to_string()));
                }
            }
        }
        Message::BookmarksForTagFetched(result) => match result {
            Ok(bookmarks) => {
                model.showing_starred = false;
                model.initial = false;
                model.bookmark_items = BookmarkItems::from(bookmarks);
                model.bookmark_items.tag = model.pending_bookmark_tag.take();
                model.sync_starred_markers();
                model.active_pane = ActivePane::List;
            }
            Err(e) => model.user_message = Some(UserMessage::error(&format!("{e}"))),
        },
        Message::ShowGlobalTagsList => {
            model.global_tags_mode = true;
            model.showing_starred_tags = false;
            model.related_tags = None;
            model.tag_search_input.reset();
            model.active_pane = ActivePane::TagsList;
            cmds.push(Command::FetchGlobalTags);
        }
        Message::GlobalTagsFetched(tags, errors) => {
            // Same "don't yank the user out of whatever they're doing"
            // reasoning as the plain `TagsFetched` arm above - this just
            // refreshes the data.
            model.set_all_tag_items(tags);

            if !errors.is_empty() {
                model.user_message = Some(UserMessage::error(&format!(
                    "some databases couldn't be read: {}",
                    errors.join("; ")
                )));
            }
        }
        Message::BookmarksForTagAcrossDatabasesFetched(results, errors) => {
            model.showing_starred = false;
            model.initial = false;

            if results.is_empty() {
                model.bookmark_items = BookmarkItems::default();
                model.user_message = Some(UserMessage::info(
                    "no bookmarks found for this tag in any database",
                ));
            } else {
                let items: Vec<BookmarkItem> = results
                    .into_iter()
                    .map(|(db_name, db_path, bookmark)| {
                        BookmarkItem::with_source_db(bookmark, db_name, db_path)
                    })
                    .collect();
                model.bookmark_items = BookmarkItems::from(items);
                model.bookmark_items.tag = model.pending_bookmark_tag.take();

                if !errors.is_empty() {
                    model.user_message = Some(UserMessage::error(&format!(
                        "some databases couldn't be searched: {}",
                        errors.join("; ")
                    )));
                }
            }

            model.sync_starred_markers();
            model.active_pane = ActivePane::List;
        }
        Message::StartRenameTag => {
            model.start_rename_selected_tag();
        }
        Message::RenameTagInputGotEvent(event) => {
            handle_input_event(&mut model.rename_tag_input, &event);
            model.recompute_rename_tag_suggestions();
        }
        Message::RenameTagSuggestionNext => model.rename_tag_suggestion_next(),
        Message::RenameTagSuggestionPrev => model.rename_tag_suggestion_previous(),
        Message::AcceptRenameTagSuggestion => model.accept_selected_rename_tag_suggestion(),
        Message::DismissRenameTagSuggestions => model.dismiss_rename_tag_suggestions(),
        Message::RequestSaveRenameTag => {
            if let Some(c) = model.request_save_rename_tag() {
                cmds.push(c);
            }
        }
        Message::RequestExitRenameTag => {
            model.cancel_rename_tag();
        }
        Message::TagRenamed(old_name, new_name, result) => match result {
            Ok(count) => {
                model.clear_nav_history();
                let word = if count == 1 { "bookmark" } else { "bookmarks" };
                model.user_message = Some(
                    UserMessage::info(&format!(
                        "renamed tag \"{old_name}\" to \"{new_name}\" ({count} {word} updated)!"
                    ))
                    .with_frames_left(3),
                );
                // Refresh the tag list (and, if it's currently showing
                // bookmarks for a tag, that too) so names/counts reflect
                // the rename immediately, rather than only on next visit.
                if let Some(related) = &model.related_tags {
                    // still showing the tags connected to one tag: refresh
                    // that list (the tag itself may be the one renamed)
                    let origin = if related.origin == old_name {
                        new_name.clone()
                    } else {
                        related.origin.clone()
                    };
                    cmds.push(Command::FetchRelatedTags(origin));
                } else if model.global_tags_mode {
                    cmds.push(Command::FetchGlobalTags);
                } else {
                    cmds.push(Command::FetchTags);
                }
            }
            Err(e) => {
                model.user_message =
                    Some(UserMessage::error(&format!("couldn't rename tag: {e}")));
            }
        },
        Message::ShowStarred => {
            cmds.push(Command::FetchStarredBookmarks);
        }
        Message::StarredBookmarksFetched(result) => match result {
            Ok(bookmarks) => {
                model.showing_starred = true;
                model.initial = false;
                if bookmarks.is_empty() {
                    model.user_message = Some(UserMessage::info("no starred bookmarks yet"));
                    model.bookmark_items = BookmarkItems::default();
                } else {
                    model.bookmark_items = BookmarkItems::from(bookmarks);
                }
                model.sync_starred_markers();
                model.active_pane = ActivePane::List;
            }
            Err(e) => model.user_message = Some(UserMessage::error(&format!("{e}"))),
        },
        Message::StarredUrisFetched(result) => {
            if let Ok(uris) = result {
                model.starred_uris = uris;
                model.sync_starred_markers();
            }
        }
        Message::RequestToggleStar => {
            if let Some(c) = model.request_toggle_star() {
                cmds.push(c);
            }
        }
        Message::ShowRelatedTags => {
            if let Some(c) = model.request_related_tags() {
                // like any other move to a new view: remember this one, so
                // Esc comes back to it (nothing to remember when the key
                // only showed a hint)
                model.cancel_link_check();
                if !model.skip_nav_push {
                    let pane = model.active_pane;
                    model.push_nav_snapshot(pane);
                }
                cmds.push(c);
            }
        }
        Message::RelatedTagsFetched(origin, related, errors) => {
            // the answer to a Ctrl+T from the bookmarks of `origin`: if the
            // user has moved on meanwhile (Esc, another tag, ...), it no
            // longer belongs on screen
            let still_wanted = model.active_pane == ActivePane::List
                && model.bookmark_items.tag.as_deref() == Some(origin.as_str());

            if !still_wanted {
                // nothing to show
            } else if related.is_empty() {
                model.user_message = Some(UserMessage::info(&format!(
                    "no tags found for \"{origin}\""
                )));
            } else {
                model.show_related_tags(origin, related);
            }

            if still_wanted && !errors.is_empty() {
                model.user_message = Some(UserMessage::error(&format!(
                    "some databases couldn't be read: {}",
                    errors.join("; ")
                )));
            }
        }
        Message::RequestToggleTagStar => {
            if let Some(c) = model.request_toggle_tag_star() {
                cmds.push(c);
            }
        }
        Message::TagStarSet(name, starred, result) => match result {
            Ok(()) => {
                model.apply_tag_star(&name, starred);
                let msg = if starred {
                    format!("starred tag \"{name}\"!")
                } else {
                    format!("unstarred tag \"{name}\"!")
                };
                model.user_message = Some(UserMessage::info(&msg).with_frames_left(1));
            }
            Err(e) => {
                model.user_message =
                    Some(UserMessage::error(&format!("couldn't star tag: {e}")));
            }
        },
        Message::ToggleStarredTagsFilter => {
            model.toggle_starred_tags_filter();
            if model.showing_starred_tags && model.tag_items.items.is_empty() {
                model.user_message = Some(UserMessage::info(
                    "no starred tags - press * on a tag to star it (S: back to all tags)",
                ));
            }
        }
        Message::StarredTagsFetched(names) => model.starred_tags = names,
        Message::StarToggled(uri, result) => match result {
            Ok(new_state) => {
                model.apply_star_toggle(&uri, new_state);
                let msg = if new_state { "starred!" } else { "unstarred!" };
                model.user_message = Some(UserMessage::info(msg).with_frames_left(1));
            }
            Err(e) => {
                model.user_message =
                    Some(UserMessage::error(&format!("couldn't toggle star: {e}")));
            }
        },
        Message::ShowDatabaseList => {
            model.show_database_list();
            cmds.push(Command::FetchDatabaseCounts {
                active_db_name: model.active_db_name.clone(),
            });
        }
        Message::DatabaseCountsFetched(counts) => {
            model.apply_db_counts(counts);
        }
        Message::AltDigitInDbList(c) => match model.push_alt_digit(c) {
            Some(AltNumber::Jump(index)) => {
                let follow_up_cmds = update(model, Message::SelectDatabaseByNumber(index));
                cmds.extend(follow_up_cmds);
            }
            Some(AltNumber::Invalid) => {
                model.user_message = Some(UserMessage::error("no database has this number"));
            }
            Some(AltNumber::Wait) | None => {}
        },
        Message::SetDbView(view) => model.set_db_view(view),
        Message::CycleDbView => model.cycle_db_view(),
        Message::AltDigitTimeout => {
            if let Some(index) = model.take_expired_alt_number() {
                let follow_up_cmds = update(model, Message::SelectDatabaseByNumber(index));
                cmds.extend(follow_up_cmds);
            }
        }
        Message::ClickListRow(index) => match model.active_pane {
            ActivePane::DatabaseList | ActivePane::DatabaseSearchInput => {
                if model.db_arrange_origin.is_some() {
                    // while arranging, a click picks the number to move to
                    model.db_list_state.select(Some(index));
                } else {
                    let follow_up_cmds = update(model, Message::SelectDatabaseByNumber(index));
                    cmds.extend(follow_up_cmds);
                }
            }
            ActivePane::FolderList => {
                let follow_up_cmds = update(model, Message::SelectFolderByNumber(index));
                cmds.extend(follow_up_cmds);
            }
            ActivePane::FolderContents => {
                let follow_up_cmds = update(model, Message::SelectFolderDatabaseByNumber(index));
                cmds.extend(follow_up_cmds);
            }
            _ => {}
        },
        Message::ShowFolders => {
            model.show_folders();
            cmds.push(Command::FetchDatabaseCounts {
                active_db_name: model.active_db_name.clone(),
            });
        }
        Message::EnterSelectedFolder => model.enter_selected_folder(),
        Message::SelectFolderByNumber(index) => {
            model.folder_list_state.select(Some(index));
            model.enter_selected_folder();
        }
        Message::StartCreateFolder => model.start_create_folder(),
        Message::StartRenameFolder => model.start_rename_folder(),
        Message::DeleteSelectedFolder => model.delete_selected_folder(),
        Message::ToggleMarkDatabase => model.toggle_mark_selected_db(),
        Message::StartMoveDatabases => model.start_move_databases(),
        Message::SwitchToFolderDatabase => {
            if let Some(c) = model.request_switch_to_folder_db() {
                cmds.push(c);
            }
        }
        Message::SelectFolderDatabaseByNumber(index) => {
            model.folder_dbs_state.select(Some(index));
            if let Some(c) = model.request_switch_to_folder_db() {
                cmds.push(c);
            }
        }
        Message::StartLinkCheck => {
            if let Some(c) = model.start_link_check() {
                cmds.push(c);
            }
        }
        Message::LinkCheckProgress { id, done } => {
            model.apply_link_check_progress(id, done);
        }
        Message::LinkCheckFinished(outcome) => {
            model.apply_link_check_result(outcome);
        }
        Message::StartArrangeDatabases => {
            model.start_arrange_databases();
        }
        Message::ConfirmArrangeDatabases => {
            model.confirm_arrange_databases();
        }
        Message::CancelArrangeDatabases => {
            model.cancel_arrange_databases();
        }
        Message::StartRenameDatabase => {
            model.start_rename_database();
        }
        Message::DatabaseRenamed(outcome) => {
            model.db_rename_in_flight = false;
            let mut outcome = outcome;

            if let Some(new_pool) = outcome.pool.take() {
                model.pool = new_pool;
            }

            match &outcome.error {
                Some(e) => {
                    model.user_message = Some(UserMessage::error(&format!(
                        "couldn't rename database: {e}"
                    )));
                }
                None => {
                    model.apply_database_renamed(&outcome);
                    model.user_message = Some(
                        UserMessage::info(&format!("renamed to \"{}\"!", outcome.new_name))
                            .with_frames_left(1),
                    );
                    cmds.push(Command::FetchDatabaseCounts {
                        active_db_name: model.active_db_name.clone(),
                    });
                }
            }
        }
        Message::RequestSwitchDatabase => match model.db_list_purpose {
            DbListPurpose::Switch => {
                if let Some(c) = model.request_switch_to_selected_database() {
                    cmds.push(c);
                }
            }
            DbListPurpose::Move => {
                model.request_move_to_selected_database();
            }
        },
        Message::SelectDatabaseByNumber(index) => {
            // Same "select + confirm" shortcut as `SelectModeByNumber`,
            // reusing `RequestSwitchDatabase`'s own switch-vs-move logic
            // rather than duplicating it here.
            model.db_list_state.select(Some(index));
            let follow_up_cmds = update(model, Message::RequestSwitchDatabase);
            cmds.extend(follow_up_cmds);
        }
        Message::DatabaseSearchInputGotEvent(event) => {
            handle_input_event(&mut model.db_search_input, &event);
            model.filter_databases();
        }
        Message::SubmitDatabaseSearch => {
            model.confirm_database_search();
        }
        Message::CancelDatabaseSearch => {
            model.cancel_database_search();
        }
        Message::StartNewDatabaseName => {
            model.start_new_database_name();
        }
        Message::NewDatabaseNameGotEvent(event) => {
            handle_input_event(&mut model.new_db_name_input, &event);
        }
        Message::RequestCreateDatabase => {
            let cmd = match model.db_name_purpose {
                DbNamePurpose::Create => model.request_create_database(),
                DbNamePurpose::Rename(_) => model.request_rename_database(),
                DbNamePurpose::CreateFolder | DbNamePurpose::RenameFolder(_) => {
                    model.submit_folder_name();
                    None
                }
            };
            if let Some(c) = cmd {
                cmds.push(c);
            }
        }
        Message::DatabaseSwitched(result) => match result {
            Ok((new_pool, display_name)) => {
                model.pool = new_pool;
                model.apply_database_switch(display_name);
                cmds.push(Command::FetchAllBookmarks);
                cmds.push(Command::FetchStarredUris);
                model.user_message =
                    Some(UserMessage::info("switched database!").with_frames_left(1));
            }
            Err(e) => {
                model.user_message =
                    Some(UserMessage::error(&format!("couldn't switch database: {e}")));
            }
        },
        Message::ShowGlobalSearch => {
            model.global_search_mode = true;
            model.note_search_mode = false;
            model.search_scope = SearchScope::All;
            model.dismiss_search_tag_suggestions();
            model.search_input.reset();
            model.initial = false;
            model.active_pane = ActivePane::SearchInput;
            cmds.push(Command::GlobalSearch(None, SearchScope::All));
        }
        Message::ToggleNoteSearch => {
            if model.note_search_mode {
                // turn note search off, same as cancelling the search input
                model.note_search_mode = false;
                model.search_input.reset();
                model.initial = false;
                model.active_pane = ActivePane::List;
                cmds.push(Command::FetchAllBookmarks);
            } else {
                model.note_search_mode = true;
                model.global_search_mode = false;
                model.search_scope = SearchScope::All;
                model.dismiss_search_tag_suggestions();
                model.search_input.reset();
                model.initial = false;
                model.active_pane = ActivePane::SearchInput;
                cmds.push(Command::SearchNotes(None));
            }
        }
        Message::RequestMoveSelectedBookmark => {
            model.start_move_selected_bookmark();
            if model.active_pane == ActivePane::DatabaseList {
                cmds.push(Command::FetchDatabaseCounts {
                    active_db_name: model.active_db_name.clone(),
                });
            }
        }
        Message::RequestMoveMarkedBookmarks => {
            model.start_move_marked_bookmarks();
            if model.active_pane == ActivePane::DatabaseList {
                cmds.push(Command::FetchDatabaseCounts {
                    active_db_name: model.active_db_name.clone(),
                });
            }
        }
        Message::ToggleMarkForMove => {
            model.toggle_mark_for_move();
        }
        Message::BookmarksMoved(result) => match result {
            Ok((count, target_display_name)) => {
                model.apply_bookmarks_moved();
                model.active_pane = ActivePane::List;
                let word = if count == 1 { "bookmark" } else { "bookmarks" };
                model.user_message = Some(
                    UserMessage::info(&format!(
                        "moved {count} {word} to \"{target_display_name}\"!"
                    ))
                    .with_frames_left(2),
                );
            }
            Err(e) => {
                model.move_pending.clear();
                model.move_last_uris.clear();
                model.db_list_purpose = DbListPurpose::Switch;
                model.active_pane = ActivePane::List;
                model.user_message =
                    Some(UserMessage::error(&format!("couldn't move bookmark(s): {e}")));
            }
        },
        Message::GlobalSearchFinished(results, errors) => {
            model.showing_starred = false;
            model.initial = false;

            if results.is_empty() {
                model.bookmark_items = BookmarkItems::default();
                model.user_message = Some(UserMessage::info(
                    "no bookmarks found across any database",
                ));
            } else {
                let items: Vec<BookmarkItem> = results
                    .into_iter()
                    .map(|(db_name, db_path, bookmark)| {
                        BookmarkItem::with_source_db(bookmark, db_name, db_path)
                    })
                    .collect();
                model.bookmark_items = BookmarkItems::from(items);

                if !errors.is_empty() {
                    model.user_message = Some(UserMessage::error(&format!(
                        "some databases couldn't be searched: {}",
                        errors.join("; ")
                    )));
                }
            }

            model.sync_starred_markers();

            // Don't force the active pane back to List here - this message
            // also arrives after every keystroke's live search (not just a
            // confirmed Enter), so doing that would kick the user out of
            // the search box after typing a single character. SubmitSearch
            // already switches to List when the search is actually
            // confirmed, same as the plain/note search paths.
        }
        Message::RequestDeleteBookmark => {
            model.request_delete_selected_bookmark();
        }
        Message::BookmarkDeleted(uri, result) => match result {
            Ok(_) => {
                model.remove_bookmark_by_uri(&uri);
                model.marked_uris.remove(&uri);
                model.sync_starred_markers();
                model.user_message =
                    Some(UserMessage::info("bookmark deleted!").with_frames_left(1));
            }
            Err(e) => {
                model.user_message = Some(UserMessage::error(&format!(
                    "couldn't delete bookmark: {e}"
                )));
            }
        },
        Message::RequestDeleteAllVisible => {
            model.request_delete_all_visible();
        }
        Message::BookmarksDeleted(result) => match result {
            Ok(count) => {
                model.clear_nav_history();
                model.bookmark_items = BookmarkItems::default();
                model.marked_uris.clear();
                let word = if count == 1 { "link" } else { "links" };
                model.user_message = Some(
                    UserMessage::info(&format!("deleted {count} {word}!")).with_frames_left(2),
                );
            }
            Err(e) => {
                model.user_message = Some(UserMessage::error(&format!(
                    "couldn't delete all bookmarks: {e}"
                )));
            }
        },
        Message::StartEditBookmark(uri_editable) => {
            model.start_edit_selected_bookmark(uri_editable);
            // Refetches `all_tag_items` (used for tag-name suggestions in
            // this screen) right as it opens, on top of the one bmm does
            // at startup - so suggestions are current even if a tag was
            // added/renamed/deleted somewhere else in this same session
            // since then.
            cmds.push(Command::FetchTags);
        }
        Message::StartAddBookmark => {
            model.start_add_new_bookmark();
            cmds.push(Command::FetchTags);
        }
        Message::SuggestionTagsFetched(names) => {
            model.other_db_tag_names = names;
            // suggestions may already be showing - refresh them
            if model.tag_suggest_other_dbs && model.edit_focus == EditField::Tags {
                model.recompute_tag_suggestions();
            }
        }
        Message::EditFieldGotEvent(event) => match model.edit_focus {
            EditField::Uri => {
                handle_input_event(&mut model.edit_uri_input, &event);
            }
            EditField::Title => {
                handle_input_event(&mut model.edit_title_input, &event);
            }
            EditField::Tags => {
                handle_input_event(&mut model.edit_tags_input, &event);
                model.recompute_tag_suggestions();
            }
        },
        Message::EditFieldNext => model.edit_focus_next(),
        Message::EditFieldPrev => model.edit_focus_previous(),
        Message::TagSuggestionNext => model.tag_suggestion_next(),
        Message::TagSuggestionPrev => model.tag_suggestion_previous(),
        Message::AcceptTagSuggestion => model.accept_selected_tag_suggestion(),
        Message::DismissTagSuggestions => model.dismiss_tag_suggestions(),
        Message::ToggleAllTagSuggestions => model.toggle_all_tag_suggestions(),
        Message::ToggleOtherDbTagSuggestions => {
            if model.toggle_other_db_tag_suggestions() {
                // fetched fresh each time it's switched on
                cmds.push(Command::FetchSuggestionTags);
            }
        }
        Message::RequestSaveBookmarkEdit => {
            model.request_save_edit();
        }
        Message::RequestExitEdit => {
            model.request_exit_edit();
        }
        Message::BookmarkUpdated(result) => match result {
            Ok(()) => {
                let title = {
                    let t = model.edit_title_input.value().trim();
                    if t.is_empty() { None } else { Some(t.to_string()) }
                };
                let tags = {
                    let t = model.edit_tags_input.value().trim();
                    if t.is_empty() { None } else { Some(t.to_string()) }
                };
                let new_uri = if model.edit_is_new {
                    let u = model.edit_uri_input.value().trim().to_string();
                    Some(crate::domain::normalize_uri_scheme(u))
                } else {
                    let u = model.edit_uri_input.value().trim();
                    if model.edit_uri_editable && u != model.edit_original_uri.trim() {
                        Some(crate::domain::normalize_uri_scheme(u.to_string()))
                    } else {
                        None
                    }
                };
                let was_new = model.edit_is_new;
                model.clear_nav_history();
                model.apply_bookmark_edit_locally(new_uri, title, tags);
                model.cancel_edit();
                let msg = if was_new { "bookmark saved!" } else { "bookmark updated!" };
                model.user_message = Some(UserMessage::info(msg).with_frames_left(1));
            }
            Err(e) => {
                model.user_message =
                    Some(UserMessage::error(&format!("couldn't update bookmark: {e}")));
            }
        },
        Message::StartNoteEdit => {
            if let Some(uri) = model.get_selected_bookmark_uri() {
                model.note_action = NoteAction::Edit;
                model.note_db_path = model.get_selected_source_db_path();
                cmds.push(Command::FetchNote(uri, model.note_db_path.clone()));
            }
        }
        Message::RequestDeleteNote => {
            if let Some(c) = model.request_delete_note_for_selected() {
                cmds.push(c);
            }
        }
        Message::NoteFetched(uri, result) => match result {
            Ok(note) => model.handle_note_fetched(uri, note),
            Err(e) => model.user_message = Some(UserMessage::error(&format!("{e}"))),
        },
        Message::NoteExistenceFetched(uri, db_path, result) => {
            // Background enrichment for the details box - failures aren't
            // shown to the user, the "Notes" line just stays hidden and
            // it'll be retried next time this bookmark is selected.
            if let Ok(has_note) = result {
                for item in model.bookmark_items.items.iter_mut() {
                    // the same uri can be listed from several databases,
                    // each with its own note
                    if item.bookmark.uri == uri
                        && item.source_db.as_ref().map(|(_, path)| path) == db_path.as_ref()
                    {
                        item.has_note = Some(has_note);
                    }
                }
            }
        }
        Message::NoteInputGotEvent(event) => {
            handle_input_event(&mut model.note_input, &event);
        }
        Message::RequestSaveNote => {
            model.request_save_note();
        }
        Message::RequestExitNote => {
            model.request_exit_note();
        }
        Message::NoteSaved(result) => match result {
            Ok(()) => {
                let was_delete = model.note_action == NoteAction::Delete;

                let has_note = if was_delete {
                    false
                } else {
                    !model.note_input.value().trim().is_empty()
                };
                for item in model.bookmark_items.items.iter_mut() {
                    if item.bookmark.uri == model.note_uri
                        && item.source_db.as_ref().map(|(_, path)| path)
                            == model.note_db_path.as_ref()
                    {
                        item.has_note = Some(has_note);
                    }
                }

                model.cancel_note_edit();
                let msg = if was_delete { "note deleted!" } else { "note saved!" };
                model.user_message = Some(UserMessage::info(msg).with_frames_left(1));
            }
            Err(e) => {
                model.user_message =
                    Some(UserMessage::error(&format!("couldn't save note: {e}")));
            }
        },
        Message::ConfirmYes => {
            if let Some(confirmation) = model.pending_confirmation.take() {
                match confirmation {
                    PendingConfirmation::DeleteBookmark(uri, target_db_path) => {
                        cmds.push(Command::DeleteBookmark(uri, target_db_path));
                        model.active_pane = ActivePane::List;
                    }
                    PendingConfirmation::DeleteAllVisible { items, .. } => {
                        cmds.push(Command::DeleteBookmarks(items));
                        model.active_pane = ActivePane::List;
                    }
                    PendingConfirmation::SaveEdit => {
                        let title = {
                            let t = model.edit_title_input.value().trim();
                            if t.is_empty() { None } else { Some(t.to_string()) }
                        };
                        let tags: Vec<String> = model
                            .edit_tags_input
                            .value()
                            .split(',')
                            .map(|t| t.trim().to_string())
                            .filter(|t| !t.is_empty())
                            .collect();

                        if model.edit_is_new {
                            let uri = model.edit_uri_input.value().trim().to_string();
                            cmds.push(Command::UpdateBookmark {
                                uri,
                                new_uri: None,
                                title,
                                tags,
                                is_new: true,
                                target_db_path: None,
                            });
                        } else {
                            let new_uri = {
                                let u = model.edit_uri_input.value().trim();
                                if model.edit_uri_editable && u != model.edit_original_uri.trim() {
                                    Some(u.to_string())
                                } else {
                                    None
                                }
                            };

                            cmds.push(Command::UpdateBookmark {
                                uri: model.edit_original_uri.clone(),
                                new_uri,
                                title,
                                tags,
                                is_new: false,
                                target_db_path: model.edit_target_db_path.clone(),
                            });
                        }
                        model.active_pane = ActivePane::EditBookmark;
                    }
                    PendingConfirmation::DiscardEdit => {
                        model.cancel_edit();
                    }
                    PendingConfirmation::SaveNote => {
                        let note = {
                            let n = model.note_input.value().trim();
                            if n.is_empty() { None } else { Some(n.to_string()) }
                        };

                        cmds.push(Command::SaveNote {
                            uri: model.note_uri.clone(),
                            note,
                            target_db_path: model.note_db_path.clone(),
                        });
                        model.active_pane = ActivePane::Notes;
                    }
                    PendingConfirmation::DiscardNote => {
                        model.cancel_note_edit();
                    }
                    PendingConfirmation::DeleteNote(uri) => {
                        model.note_action = NoteAction::Delete;
                        cmds.push(Command::SaveNote {
                            uri,
                            note: None,
                            target_db_path: model.note_db_path.clone(),
                        });
                        model.active_pane = ActivePane::List;
                    }
                    PendingConfirmation::TooManyLinksWarning(_) => {
                        model.active_pane = model.pane_before_confirm;
                    }
                    PendingConfirmation::MoveBookmarks {
                        items,
                        target_db_path,
                        target_display_name,
                        ..
                    } => {
                        model.move_last_uris = items.iter().map(|(u, _)| u.clone()).collect();
                        cmds.push(Command::MoveBookmarks {
                            items,
                            target_db_path,
                            target_display_name,
                        });
                        model.active_pane = ActivePane::List;
                    }
                }
            }
        }
        Message::ConfirmNo => {
            model.cancel_confirm();
        }
        Message::CopyURIToClipboard => {
            if let Some(uri) = model.get_uri_under_cursor() {
                cmds.push(Command::CopyContentToClipboard(uri));
            }
        }
        Message::CopyURIsToClipboard => {
            let uris = model
                .bookmark_items
                .items
                .iter()
                .map(|bi| bi.bookmark.uri.as_str())
                .collect::<Vec<_>>();

            if !uris.is_empty() {
                cmds.push(Command::CopyContentToClipboard(uris.join("\n")));
            }
        }
        Message::ContentCopiedToClipboard(result) => {
            if let Err(error) = result {
                model.user_message = Some(UserMessage::error(&format!(
                    "couldn't copy url to clipboard: {error}"
                )));
            } else {
                model.user_message = Some(UserMessage::info("copied!").with_frames_left(1));
            }
        }
    }

    if let Some(c) = model.maybe_fetch_note_existence_for_selected() {
        cmds.push(c);
    }

    if let Some(message) = &mut model.user_message {
        let clear = if message.frames_left == 0 {
            true
        } else {
            message.frames_left -= 1;
            false
        };

        if clear {
            model.user_message = None;
        }
    }

    cmds
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::{SavedBookmark, TagStats};
    use crate::persistence::RelatedTag;

    #[tokio::test]
    async fn notes_of_global_search_results_use_their_source_database() {
        let mut model = model_on_the_bookmarks_of_a_tag("rust").await;
        let bookmark = || SavedBookmark {
            uri: "https://example.com".to_string(),
            title: None,
            tags: None,
        };
        let path = Some("/data/other.db".to_string());

        let cmds = update(
            &mut model,
            Message::GlobalSearchFinished(
                vec![(
                    "other.db".to_string(),
                    "/data/other.db".to_string(),
                    bookmark(),
                )],
                vec![],
            ),
        );
        model.active_pane = ActivePane::List;
        model.bookmark_items.state.select(Some(0));
        let check = model.maybe_fetch_note_existence_for_selected();
        assert!(
            cmds.iter()
                .chain(check.iter())
                .any(|c| matches!(c, Command::FetchNoteExists(_, p) if *p == path))
        );

        update(
            &mut model,
            Message::NoteExistenceFetched(bookmark().uri, path.clone(), Ok(true)),
        );
        assert_eq!(model.bookmark_items.items[0].has_note, Some(true));

        let cmds = update(&mut model, Message::StartNoteEdit);
        assert!(
            cmds.iter()
                .any(|c| matches!(c, Command::FetchNote(_, p) if *p == path))
        );
    }

    async fn model_on_the_bookmarks_of_a_tag(tag: &str) -> Model {
        let pool = sqlx::SqlitePool::connect("sqlite://:memory:")
            .await
            .expect("in-memory pool should open");
        let mut model = Model::default(
            &pool,
            TuiContext::Tags,
            TerminalDimensions {
                width: 200,
                height: 60,
            },
            "bmm.db".to_string(),
        );

        // Tags List -> Enter on `tag`
        model.set_all_tag_items(vec![TagStats {
            name: tag.to_string(),
            num_bookmarks: 1,
        }]);
        model.active_pane = ActivePane::TagsList;
        // Enter on the tag (remembers the Tags List for Esc), then its
        // bookmarks arrive
        update(&mut model, Message::ShowBookmarksForTag);
        update(
            &mut model,
            Message::BookmarksForTagFetched(Ok(vec![SavedBookmark {
                uri: "https://example.com".to_string(),
                title: None,
                tags: Some(tag.to_string()),
            }])),
        );
        model
    }

    fn related(name: &str, hops: usize) -> RelatedTag {
        RelatedTag {
            name: name.to_string(),
            hops,
            num_bookmarks: 1,
        }
    }

    #[tokio::test]
    async fn ctrl_t_then_esc_comes_back_to_the_tags_bookmarks() {
        let mut model = model_on_the_bookmarks_of_a_tag("cyber").await;
        assert_eq!(model.active_pane, ActivePane::List);

        // Ctrl+T asks for the related tags ...
        let cmds = update(&mut model, Message::ShowRelatedTags);
        assert!(
            cmds.iter()
                .any(|c| matches!(c, Command::FetchRelatedTags(t) if t == "cyber"))
        );

        // ... and when they arrive, the Tags List shows them
        update(
            &mut model,
            Message::RelatedTagsFetched(
                "cyber".to_string(),
                vec![related("cyber", 0), related("hacking", 1)],
                vec![],
            ),
        );
        assert_eq!(model.active_pane, ActivePane::TagsList);
        assert_eq!(model.tag_items.items.len(), 2);
        assert!(model.related_tags.is_some());

        // Esc goes back to the bookmarks of "cyber", not the plain tag list
        update(&mut model, Message::GoBackOrQuit);
        assert_eq!(model.active_pane, ActivePane::List);
        assert_eq!(model.bookmark_items.tag.as_deref(), Some("cyber"));
        assert!(model.related_tags.is_none());
    }

    #[tokio::test]
    async fn an_answer_that_arrives_after_the_user_moved_on_is_dropped() {
        let mut model = model_on_the_bookmarks_of_a_tag("cyber").await;
        update(&mut model, Message::ShowRelatedTags);

        // the user goes back to the tag list before the answer arrives
        update(&mut model, Message::GoBackOrQuit);
        assert_eq!(model.active_pane, ActivePane::TagsList);

        update(
            &mut model,
            Message::RelatedTagsFetched(
                "cyber".to_string(),
                vec![related("cyber", 0), related("hacking", 1)],
                vec!["old.db: broken".to_string()],
            ),
        );

        assert_eq!(model.active_pane, ActivePane::TagsList);
        assert!(model.related_tags.is_none());
        assert_eq!(model.tag_items.items.len(), 1);
        assert!(model.user_message.is_none());
    }

    #[tokio::test]
    async fn ctrl_t_on_a_list_that_is_not_a_tags_bookmarks_only_hints() {
        let mut model = model_on_the_bookmarks_of_a_tag("cyber").await;
        // a fresh list (eg. a search) is not "the bookmarks of a tag"
        model.bookmark_items = BookmarkItems::from(Vec::<SavedBookmark>::new());

        let cmds = update(&mut model, Message::ShowRelatedTags);

        assert!(
            !cmds
                .iter()
                .any(|c| matches!(c, Command::FetchRelatedTags(_)))
        );
        assert!(model.user_message.is_some());
        assert_eq!(model.active_pane, ActivePane::List);
    }
}
