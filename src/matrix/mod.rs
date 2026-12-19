//! Service layer over matrix-sdk. All homeserver traffic runs on the tokio runtime
//! ([`crate::support::runtime`]), and nothing here depends on widgets.

mod access;
mod account;
mod alias_route;
mod aliases;
mod archive;
mod browse;
pub(crate) mod bulk;
mod cache_repair;
mod calls;
pub(crate) mod connection;
mod create;
mod dehydrated;
mod directory;
mod edit_thread;
mod edited;
mod encryption;
mod export;
mod extended_profile;
mod files;
mod forget;
mod header_facts;
pub(crate) mod heartbeat;
mod history;
mod homeserver_facts;
mod identity_change;
mod identity_reset;
mod image_pack_edit;
mod image_packs;
pub(crate) mod integrations;
mod invite_bulk;
pub(crate) mod invite_risk;
pub(crate) mod join_sheet;
mod jump;
mod keywords;
pub(crate) mod link_device;
mod local_aliases;
mod managed;
pub(crate) mod media;
pub(crate) mod media_fetcher;
pub(crate) mod media_limiter;
pub(crate) mod media_preview;
mod member_profile;
mod members;
mod memos;
mod mentions;
pub(crate) mod moderation;
mod mutual;
mod names;
pub(crate) mod notification_image;
mod notification_rules;
mod notifications;
pub(crate) mod notify_actions;
mod notify_gate;
mod notify_portal;
pub(crate) mod notify_toast;
pub(crate) mod own_removal;
mod pinned;
pub(crate) mod policy;
pub(crate) mod power;
mod presence;
mod preview_urls;
mod profile;
mod reaction_removal;
mod redaction;
mod reporting;
mod requests;
pub(crate) mod ring;
mod room_avatars;
mod room_bridges;
mod room_cache;
mod room_feed;
mod room_keywords;
mod room_lookup;
pub(crate) mod room_preview;
mod room_profiles;
mod room_settings;
mod saved_text;
pub(crate) mod scheduled;
mod search;
pub(crate) mod search_progress;
mod server_acl;
pub(crate) mod server_rules;
mod session;
mod sessions;
mod spaces;
pub(crate) mod stale_sync;
mod state_fetch;
mod summary;
mod support;
pub(crate) mod support_contact;
mod sync;
pub(crate) mod thread_counts;
mod thread_follow;
mod threads;
pub(crate) mod threepid;
pub(crate) mod timeline;
mod upgrade;
mod user_messages;
mod user_trust;
mod verification;
mod widgets;

#[cfg(test)]
mod integration_tests;
#[cfg(test)]
mod ruma_patch_tests;
#[cfg(test)]
mod settings_io_tests;

#[cfg(test)]
pub(crate) use access::offered_joins;
pub(crate) use access::{
    access as room_access, first_spaces, history_index, join_kind_of_room, join_rule_for,
    set_guest_access, set_join_rule_from, set_join_space, toggled_spaces, upgrade_offered, Access,
    SpaceOption, HISTORY_OFFERED,
};
pub(crate) use account::{
    change_password, read_avatar_file, set_avatar as set_account_avatar, set_avatar_mxc,
    set_display_name, upload_avatar_file,
};
pub(crate) use alias_route::{alias_opens, AliasOpens};
pub(crate) use aliases::{
    add_alias, make_main, parse_alias, remove_alias, room_aliases, RoomAliases,
};
pub(crate) use archive::{
    paginate_back as paginate_room_back, read_grouped as read_archive_grouped, read_room_events,
    ArchiveEntry, BodyState, RoomEventEntry,
};
pub(crate) use browse::{
    browse as browse_history, token_before as history_token_before, BrowseRead, Who as HistoryWho,
};
pub(crate) use calls::call_participants;
pub(crate) use create::{
    create_room, create_space, find_users, forget_room, invite_user, is_valid_alias_localpart,
    must_leave_first, open_or_create_dm, suggested_alias, CreateError, NewRoom, UserSearchResult,
    UsersFound,
};
pub(crate) use dehydrated::{
    renewing as dehydrated_renewing, start as start_dehydration, stop as stop_dehydration,
    supported as dehydration_supported,
};
pub(crate) use directory::{
    join as join_public_room, join_failure_message, knock as knock_public_room,
    networks as directory_networks, search as search_public_rooms, via_for, DirectoryError,
    JoinFailure, Network as DirectoryNetwork, PublicRoomsPage, Query as DirectoryQuery,
};
pub(crate) use edit_thread::{message_thread, needs_lookup as needs_thread_lookup, Reach};
#[cfg(test)]
pub(crate) use encryption::BackupBlock;
pub(crate) use encryption::{
    change_recovery_key, device_verified, disable_recovery, enable_recovery, export_keys,
    import_keys, keys_in_backup, recover, recovery_banner_copy, recovery_status, recovery_subtitle,
    replace_recovery, sign_out_facts, status as encryption_status, watch_recovery,
    watch_setup_done, watch_status as watch_encryption_status, EncryptionError, EncryptionStatus,
    RecoveryAffordance, RecoveryStatus, SetupDone,
};
pub(crate) use export::{
    discard as discard_export, output_file_name as export_file_name,
    page_name_in_folder as export_page_in_folder, run as run_export, Cap as ExportCap,
    ExportFormat, ExportOptions, ExportProgress, Failure as ExportFailure,
    Include as ExportInclude, Media as ExportMedia, Packaging as ExportPackaging,
    Plan as ExportPlan, Snapshot as ExportSnapshot, Stage as ExportStage, Summary as ExportSummary,
};
pub(crate) use extended_profile::{
    call_line, clear_time_zone, contact_fields, hero_call, hero_status,
    is_status as is_status_field, my_status, my_time_zone, set_status, set_time_zone,
    supports_extended_profiles, ProfileField,
};
#[cfg(test)]
pub(crate) use files::FoundLinks;
pub(crate) use files::{
    caption as attachment_caption, collect_files, format_size, link_matches_query,
    matches_query as file_matches_query, message_file, sort_files, sort_links, source_mxc,
    sticker_file, CaptionEdits, FileKind, FileSort, LinkIndex, LinkShare, RoomFile, RoomFiles,
    RoomLink, LINK_SORTS, MAX_FILE_SCAN_MESSAGES,
};
pub(crate) use header_facts::{
    watch_header, watch_power_gates, watch_power_levels, HeaderFacts, PowerGates,
};
pub(crate) use homeserver_facts::{homeserver_facts, HomeserverFacts};
pub(crate) use identity_change::{accept_identity_change, watch_identity_changes};
pub(crate) use identity_reset::{
    begin_identity_reset, cancel_identity_reset, finish_identity_reset, has_encrypted_rooms,
    IdentityReset,
};
pub(crate) use image_pack_edit::{
    can_edit_room_pack, edit_room_pack, packs_on_everywhere, remove_room_image, set_pack_everywhere,
};
pub(crate) use image_packs::{
    all_room_packs as all_room_image_packs, forget as forget_image_packs,
    forget_all as forget_all_image_packs, pack_at as room_pack_at, room_packs as room_image_packs,
    RoomPack, PACK_TYPES as ROOM_PACK_TYPES,
};
pub(crate) use invite_bulk::{decline_all as decline_all_invites, Declined};
pub(crate) use jump::{event_at, JumpResult};
pub(crate) use keywords::{add_keyword, keywords, remove_keyword};
pub(crate) use local_aliases::{
    alias_lead, check_alias, delete_local_alias, list_local_aliases, Lead, LocalAliasList,
    NameCheck,
};
pub(crate) use managed::{in_directory, managed_rooms, ManagedRoom};
pub(crate) use matrix_sdk_ui::timeline::TimelineEventItemId;
pub(crate) use member_profile::{member_profile, MemberProfile};
pub(crate) use members::{
    clear_room_member_avatar, clear_room_nick, invitable_rooms, invite_power, inviter_id,
    inviter_name, load as load_members, load_stored as load_stored_members, member_info,
    member_states, my_capabilities, names as member_names, own_level as own_power_level,
    reset_room_profile, set_room_member_avatar, set_room_member_avatar_bytes, set_room_nick,
    watch_member_events, InvitePower, MemberInfo, RoomCapabilities, Shown as MembersShown,
};
pub(crate) use memos::forget_session_memos;
pub(crate) use moderation::BannedMember;
pub(crate) use mutual::{mutual_rooms, MutualRoom, MutualRooms};
pub(crate) use names::{
    clean_name, clean_topic, mark_ambiguous, name_or_id, name_or_id_marked, profile_sender_name,
    remember_user, room_display_name, room_name_or, sender_name, set_client as set_names_client,
    shown_name, user_display_name,
};
pub(crate) use notification_rules::{
    category_on as notification_category_on, defaults as notification_defaults,
    forget as forget_notification_settings, set_category as set_notification_category,
    set_default as set_notification_default, set_mentions as set_mention_notifications,
    Category as NotificationCategory,
};
pub(crate) use notifications::{
    history_mentions, latest_event_is_highlight, layout as notification_layout, MentionEntry,
    NoticeKind, MENTION_LOG_CAP,
};
pub(crate) use notify_portal::show_update as show_action_notice;
pub(crate) use pinned::{
    pin, pin_order, pinned_with_earlier, preview_of as pin_preview, unpin, watch_pinned_ids,
    PinFile, PinnedMessage,
};
pub(crate) use presence::publish as publish_presence;
pub(crate) use preview_urls::{
    previews_off, previews_off_loaded, set_previews_off, watch as watch_preview_settings,
};
pub(crate) use profile::{
    dm_partner, ignored_users, profile_avatar, set_ignored, user_profile, ProfileAvatar,
};
pub(crate) use reaction_removal::{remove_reaction, RemoveError as ReactionRemoveError};
pub(crate) use reporting::{report_room, report_room_by_id, report_user};
pub(crate) use requests::{
    accept_knock, all_knocks, answerable_knocks, containing_spaces, room_knocks, room_label,
    sent_invites, sent_knocks, watch_knocks, withdraw, Knock, SentInvite, SentKnock,
};
pub(crate) use room_avatars::{keep as keep_room_avatars, own_room_avatars, KeptProfile};
pub(crate) use room_bridges::{bridges_line, room_bridges};
pub(crate) use room_feed::RoomFeed;
pub(crate) use room_keywords::{change_room_keyword, room_keywords};
pub(crate) use room_lookup::room_by_id;
pub(crate) use room_profiles::{own_room_profiles, watch_own_member, RoomProfile};
#[cfg(test)]
pub(crate) use room_settings::mark_invite_dropped;
pub(crate) use room_settings::{
    clear_room_alias, discard_room_session, enable_room_encryption, formatted_topic,
    invite_dropped, join_room, knock_room, last_admin, leave_room, load_room_details, mark_read,
    mark_unread, members_line, remove_room_avatar, retention_line, room_notif_mode, room_retention,
    set_directory_visibility, set_favourite, set_history_visibility, set_is_direct, set_join_rule,
    set_low_priority, set_room_alias, set_room_avatar, set_room_name, set_room_notif,
    set_room_topic, upgrade_room_version, NotifMode, RoomDetails, RoomSettingsError,
};
pub(crate) use room_settings::{encryption_of, is_server_notice_room, known as known_encryption};
pub(crate) use saved_text::saved_text;
pub(crate) use search::{
    merge_hits, search_device, search_messages, HitTarget, SearchError, SearchHit, SearchOrder,
    SearchPage,
};
pub(crate) use server_acl::{
    check as check_server_acl, server_acl, set_server_acl, AclRefusal, ServerAcl,
};
pub(crate) use session::{
    account_profile, current_session_generation, forget_saved_session, listen_session_expired,
    login_browser, login_password, logout, no_session_since, open_saved_session, probe_sign_in,
    read_saved_session, retire_session_generation, session_active, session_is, set_session_active,
    AccountProfile, FailureKind, LoggedOut, OpenedSession, SessionError, SignInMethods,
};
pub(crate) use session::{
    begin_password_reset, finish_password_reset, retains_keyring, sign_out_profile, PendingReset,
    ResetError,
};
pub(crate) use sessions::{
    account_page_url, begin_deactivate, begin_delete, devices, finish_deactivate, finish_delete,
    rename_device, uses_oauth, AccountPage, Confirm, DeviceInfo, Proof,
};
pub(crate) use spaces::{
    add_room_to_space, add_rooms_to_space, add_to_space_synced, ancestor_ids as space_ancestor_ids,
    child_ids as space_child_ids, forward_targets, invert_child_map, is_space_once_known,
    join_all_children, join_space_child, joined_children_elsewhere, joined_rooms_named,
    leave_all as leave_rooms, manageable_spaces, overview as space_overview, primary_parent,
    public_hierarchy, remove_room_from_space, set_child_orders, set_child_suggested,
    space_candidates, space_hierarchy, spaces_that_can_take, ChildJoin, ChildSummary,
    HierarchyPage, JoinCount as SpaceJoined, SpaceCandidate, SpaceOverview,
    HIERARCHY_PAGES as SPACE_PAGES,
};
pub(crate) use spaces::{
    ban_in_rooms, bulk_room_ids as space_bulk_room_ids, can_ban_in_any,
    joined_rooms as space_joined_rooms, knock_space_child, manage_facts, room_spaces,
    set_main_space, BanOutcome, RoomSpace, RoomSpaces,
};
pub(crate) use state_fetch::RawReadError;
pub(crate) use summary::{room_summary, RoomSummary, SummaryResult};
pub(crate) use sync::{
    start, stop, subscribe_to_rooms, subscription_pending, subscription_ticket,
    withdraw_notifications, MentionNote, MentionReceiver, OpenRoomReceiver, RoomDiffReceiver,
    SoundPing, SoundReceiver, TypingNoteReceiver,
};
pub(crate) use thread_counts::{ThreadCountUpdate, ThreadCounts};
pub(crate) use thread_follow::{is_following, set_following, FollowError};
pub(crate) use threads::{
    all_threads, content_preview, filter_sort_threads, is_action, markdown_to_plain,
    open_thread_list, room_threads, sender_preview, thread_poll_due, AllThreadInfo, ThreadInfo,
    ThreadSort,
};
pub(crate) use timeline::{
    fetch_forward_image, forward_cropped, forward_message, open, open_at_event, open_thread,
    resume_sending, send_text_tracked, sticker_relation, watch_send_errors, watch_typing,
    CommandSender, Delivery, EditRevision, FailedAction, FetchedRelation, ReplyBody,
    SendErrorReceiver, TimelineCommand, TimelineDiffReceiver, TimelineError, TimelineStatus,
    TimelineStatusReceiver, TypingReceiver, Typist,
};
pub(crate) use upgrade::{
    follow_predecessor, follow_successor, predecessor_above, predecessor_facts, room_of_row,
    successor_facts, verified_predecessor, watch_successor,
};
pub(crate) use user_messages::{load as load_user_messages, UserEvents, UserMessagePage};
pub(crate) use user_trust::{user_trust, UserTrust};
pub(crate) use verification::{
    accept_incoming, listen_incoming, start_device_verification, start_self_verification,
    start_user_verification, IncomingVerification, VerificationControl, VerificationControlSender,
    VerificationUpdate, VerificationUpdateReceiver,
};
#[cfg(feature = "web-embed")]
pub(crate) use widgets::watch_widget_state;
pub(crate) use widgets::{
    can_edit_layout, can_manage_widgets, is_sticker_picker, load_account_widgets, load_room_layout,
    load_room_widgets, normalize_url, placeholders_in, remove_account_widget, remove_widget,
    save_account_widget, save_widget, set_pinned as set_widget_pinned, template_url, AccountWidget,
    Layout as WidgetLayout, RoomWidget, TemplateFields, Tier, UrlProblem,
};
