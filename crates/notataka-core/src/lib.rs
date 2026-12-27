pub mod chunk;
pub mod cleanup;
pub mod config;
pub mod config_write;
pub mod export;
pub mod folders;
pub mod groups;
pub mod inbox;
pub mod instruction;
pub mod library;
pub mod library_layout;
pub mod note;
pub mod paths;
pub mod process;
pub mod provider;
pub mod ramble;
pub mod raw;
pub mod recents;
pub mod recorder;
pub mod search;
mod signals;
pub mod smart_type;
pub mod snippet;
pub mod style;
pub mod theme;
pub mod title;
pub mod transcribe;
pub mod trash;
pub mod ui_state;
pub mod vault;
pub mod wrap;

pub use chunk::{
    chunk_dir, collapse_repeats, parse_pcm_s16, piece_bounds, read_pcm_s16, split_wav,
    wav_duration, write_pcm_s16, Pcm,
};
pub use cleanup::{
    chat_completions, chat_completions_url, list_models, models_url, no_model_message,
    parse_models_response, pick_model, request_headers, resolve_model, CleanupError, CleanupJob,
    ANTHROPIC_VERSION,
};
pub use config::{
    AiConfig, Config, EditorConfig, InboxConfig, RambleConfig, ANTHROPIC_ENDPOINT,
    DEFAULT_AI_ENDPOINT, DEFAULT_AI_MODEL, DEFAULT_INBOX_DIR,
};
pub use config_write::{write_ai_settings, write_confirmed_remote, AiSettings};
pub use export::{export_message, export_obsidian, ExportReport};
pub use folders::{
    already_there_message, busy_left_message, create_folder, empty_folder_message,
    empty_library_message, find_folder, folder_of, in_location, library_trash_message,
    list_folders, move_choices, move_message, move_note, move_note_to, name_choices,
    new_folder_with_message, planned_path, search_placeholder, selection_message, trash_message,
    validate_folder_name, FolderNameError, Location, MoveChoice, FOLDER_NAME_HINT, NO_FOLDER_LABEL,
    TRASH_LABEL,
};
pub use groups::{date_group, row_date, DateGroup};
pub use inbox::{
    adopt_audio, adopt_inbox, adopt_text, ffmpeg_args, import_failed_message, import_file,
    import_text, imported_message, importing_audio_message, inbox_dir, inbox_done_dir,
    inbox_header, inbox_kind, lossy_message, prune_inbox_done, scan_inbox, text_note_body,
    transcribe_adopted_blocking, transcribe_adopted_blocking_with, Adopted, Ffmpeg, InboxCandidate,
    InboxKind, InboxLock, InboxScan, FFMPEG_MISSING,
};
pub use instruction::{
    instruction_path, load_instruction, load_instruction_from, reset_instruction_at,
    save_instruction_to, DEFAULT_INSTRUCTION,
};
pub use library::{
    library_items, list_transcripts, list_trashed_notes, live_location, new_note_folder,
    note_matches, splice_between, LibraryItem, Splice,
};
pub use library_layout::{
    fold_start, match_count_message, older_fold_message, selection_bar_shown, tier_for, GridLayout,
    Landing, Step, Tier, ALWAYS_SHOWN, OLDER_DAYS, TRASH_KEPT_MESSAGE,
};
pub use note::Note;
pub use process::{
    apply_reply, ensure_transcript_file, find_transcript_link, is_processed_note,
    is_transcript_link_line, link_line, link_target, parse_reply, process_body, process_note_file,
    process_note_file_with, processing_source, relink_transcript, transcript_stem_from_url,
    AgentReply, Processed, Shape, Source, TranscriptLink,
};
pub use provider::{
    auto_cleanup_allowed, cli_command, complete, ollama_reachable, provenance_line,
    run_cli_cleanup, run_cli_cleanup_with_timeout, second_press_within, test_transcript,
    usable_providers, CliPreset, Provider, UsableProvider, CLI_TIMEOUT,
};
pub use ramble::{
    close_action, discard_take, ramble_choice, ramble_esc, CloseAction, EscAction, RambleChoice,
    ESC_ARM_WINDOW,
};
pub use raw::{
    db_scale, has_failed_transcript, is_ramble_placeholder, is_raw_note, ramble_placeholder_now,
    ramble_placeholder_title, raw_note_body, stop_header, transcribe_failed_body_line,
    transcribe_failed_text, Waveform, TRANSCRIBING_MARKER,
};
pub use recents::{notes_from_recents, Recents};
pub use recorder::{
    audio_dir, audio_path, empty_recording_message, format_elapsed, note_stem, pw_record_args,
    pw_record_program, remute_mic_after_crash, silent_recording_message, wav_tail_level, Recorder,
    RecordingTarget, StoppedRecording, MIC_MUTED_MESSAGE,
};
pub use search::search;
pub use smart_type::{
    backspace as smart_backspace, backtick as smart_backtick, enter as smart_enter,
    space as smart_space, tab as smart_tab, Edit,
};
pub use snippet::{snippet_from_markdown, tile_preview};
pub use style::{
    byte_to_char, char_to_byte, checked_url, editor_side_margin, heading_pixels_above,
    heading_scale, headline_span, links, openable_url, snap_caret, style_spans, CharIndex,
    LinkTarget, StyleKind, StyleSpan, EDITOR_BOTTOM_MARGIN, EDITOR_LINE_PAD, EDITOR_MAX_WIDTH,
    EDITOR_MIN_GUTTER, EDITOR_TOP_MARGIN,
};
pub use theme::{ignore_theme_signal, normalize_hex, ThemeBase, ThemeColors, ThemeConfig};
pub use title::title_from_markdown;
pub use transcribe::{
    format_transcript_section, format_transcript_timestamp, job_pid_path, keep_transcript,
    land_transcript, pw_record_available, pw_record_on_path, record_available,
    record_available_on_path, recover_orphan_markers, set_transcript, transcribe_in_flight,
    transcribe_note_blocking, transcript_dir, transcript_fold, transcript_header, transcript_path,
    transcript_timestamp_now, voxtype_available, voxtype_on_path, voxtype_prefix_args,
    voxtype_program, TranscribeJob, TranscribeResult, TranscriptFold,
};
pub use trash::{
    delete_forever, delete_forever_press, empty_trash, find_trashed, list_trashed, purge_trash,
    restore_note, set_trashed_at, trash_dir, trash_note, TrashedNote, DELETE_FOREVER_ARM_WINDOW,
    TRASH_RETENTION, UNDO_WINDOW,
};
pub use ui_state::{first_words, pin_preview, pins_json, pins_path, PinChange, Pins, MAX_PINS};
pub use vault::{has_content, new_note_filename, should_persist_note, Vault};
pub use wrap::{clipboard_url, toggle_unordered_list, wrap_link, wrap_selection};
