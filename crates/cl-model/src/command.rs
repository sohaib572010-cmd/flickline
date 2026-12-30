//! Every project mutation is a [`Command`] (ADR-0005).

use crate::anim::Interp;
use crate::project::{EditFlags, MediaAsset, Preset, ProjectSettings};
use crate::props::Transition;
use crate::speed::Speed;
use crate::timeline::{Clip, Marker, MulticamGroup, TrackKind};
use cl_core::{ClipId, GroupId, KeyframeId, MarkerId, MediaId, PresetId, Time, TrackId, Vec2};
use serde::{Deserialize, Serialize};

/// Where inserted/moved clips go.
/// Changes to files in the media bin; an empty string clears a text.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase", default)]
pub struct MediaPatch {
    pub name: Option<String>,
    pub bin: Option<String>,
    pub label: Option<String>,
    pub marks: Option<cl_core::TimeRange>,
    pub clear_marks: bool,
    pub subclips: Option<Vec<crate::project::Subclip>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase", default)]
pub struct TrackAudio {
    pub volume_db: f32,
    pub pan: f32,
    pub fx: Vec<crate::props::AudioFx>,
    pub duck: Option<crate::props::Duck>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum TrackTarget {
    /// Pick automatically by clip kind (main track for the first video, free
    /// overlay track otherwise, free audio track for audio, ...).
    Auto,
    /// The main track (ripple insert at the nearest cut when the magnet is on).
    Main,
    Existing {
        id: TrackId,
    },
    NewAbove {
        id: TrackId,
    },
    NewBelow {
        id: TrackId,
    },
}

/// What happens to clips that are already there.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub enum PlaceMode {
    /// They stay; the new clips go to a free track when there is no room (the
    /// main track with the magnet on makes room at the nearest cut).
    #[default]
    Auto,
    /// They are split and pushed later.
    Insert,
    /// They are cut back or removed.
    Overwrite,
    /// The clip there gets the new content.
    Replace,
}

/// Clips of one track to paste; their starts count from the paste time.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct PasteLane {
    /// Where they came from, used when it still exists and is free.
    pub track: Option<TrackId>,
    pub clips: Vec<Clip>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub enum Edge {
    Start,
    End,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum SplitScope {
    /// Split the given clips.
    Clips { ids: Vec<ClipId> },
    /// Split clips under the playhead on the main track.
    Main,
    /// Split all clips under the playhead on unlocked tracks.
    AllTracks,
}

/// Attribute groups for copy/paste attributes and "Apply to all".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase", default)]
pub struct AttrMask {
    pub transform: bool,
    pub blend: bool,
    pub mask: bool,
    pub adjustment: bool,
    pub filter: bool,
    pub effects: bool,
    pub animation: bool,
    pub speed: bool,
    pub audio: bool,
    /// Font, colours and bubble of texts and captions.
    pub text_style: bool,
}

impl AttrMask {
    pub const ALL: Self = Self {
        transform: true,
        blend: true,
        mask: true,
        adjustment: true,
        filter: true,
        effects: true,
        animation: true,
        speed: true,
        audio: true,
        text_style: true,
    };
}

/// A keyframe value: scalar or 2D.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(untagged)]
pub enum KfValue {
    Scalar(f32),
    Vec2(Vec2),
}

/// Track flag changes (unset fields are left unchanged).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase", default)]
pub struct TrackFlags {
    pub locked: Option<bool>,
    pub hidden: Option<bool>,
    pub muted: Option<bool>,
    pub solo: Option<bool>,
    /// Empty: back to the default name.
    pub name: Option<String>,
    /// Zero: the default height.
    pub height: Option<u16>,
    /// Empty: no colour.
    pub color: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct ClipTime {
    pub id: ClipId,
    pub start: Time,
    pub duration: Time,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Command {
    // ---- media ----
    ImportMedia {
        assets: Vec<MediaAsset>,
    },
    RemoveMedia {
        ids: Vec<MediaId>,
    },
    #[serde(rename_all = "camelCase")]
    RelinkMedia {
        id: MediaId,
        path: String,
        content_hash: String,
    },
    /// Probe/proxy status updates (not undoable).
    UpdateMedia {
        asset: MediaAsset,
    },

    // ---- clip placement ----
    InsertClips {
        at: Time,
        track: TrackTarget,
        clips: Vec<Clip>,
        #[serde(default)]
        mode: PlaceMode,
    },
    MoveClips {
        ids: Vec<ClipId>,
        delta: Time,
        track: Option<TrackTarget>,
        #[serde(default)]
        mode: PlaceMode,
        /// Leave linked clips alone.
        #[serde(default)]
        unlinked: bool,
    },
    #[serde(rename_all = "camelCase")]
    TrimClip {
        id: ClipId,
        edge: Edge,
        new_time: Time,
        ripple: bool,
        /// Leave linked clips alone.
        #[serde(default)]
        unlinked: bool,
    },
    RollEdit {
        left: ClipId,
        right: ClipId,
        cut: Time,
        /// Leave linked clips alone.
        #[serde(default)]
        unlinked: bool,
    },
    /// Moves a clip between its neighbours, which give and take the time.
    SlideClip {
        id: ClipId,
        delta: Time,
        /// Leave linked clips alone.
        #[serde(default)]
        unlinked: bool,
    },
    /// Adds copied clips. Links between them are renewed; `groups` lists the
    /// ones to group again.
    PasteClips {
        at: Time,
        lanes: Vec<PasteLane>,
        #[serde(default)]
        groups: Vec<Vec<ClipId>>,
        #[serde(default)]
        mode: PlaceMode,
    },
    /// Cuts everything between two times out of all unlocked tracks.
    DeleteRange {
        start: Time,
        end: Time,
        ripple: bool,
    },
    /// Opens a gap on all unlocked tracks.
    InsertTime {
        at: Time,
        duration: Time,
    },
    /// Closes the gap at `at`, or all gaps of a track.
    CloseGaps {
        track: TrackId,
        at: Option<Time>,
    },
    /// Splits a caption at a character (Unicode scalars) of its text.
    #[serde(rename_all = "camelCase")]
    SplitCaption {
        id: ClipId,
        offset: u32,
        /// `None`: where the word at `offset` is spoken.
        at: Option<Time>,
    },
    /// Places clips without source time (captions, texts, stickers, effects) at
    /// exact times on their tracks.
    SetTimes {
        items: Vec<ClipTime>,
    },
    /// Joins neighbouring captions of a track into one.
    MergeCaptions {
        ids: Vec<ClipId>,
    },
    SlipClip {
        id: ClipId,
        delta: Time,
        /// Leave linked clips alone.
        #[serde(default)]
        unlinked: bool,
    },
    Split {
        time: Time,
        scope: SplitScope,
        /// Leave linked clips alone.
        #[serde(default)]
        unlinked: bool,
    },
    DeleteClips {
        ids: Vec<ClipId>,
        ripple: bool,
        /// Leave linked clips alone.
        #[serde(default)]
        unlinked: bool,
    },
    DeleteLeft {
        time: Time,
        ids: Vec<ClipId>,
        /// Leave linked clips alone.
        #[serde(default)]
        unlinked: bool,
    },
    DeleteRight {
        time: Time,
        ids: Vec<ClipId>,
        /// Leave linked clips alone.
        #[serde(default)]
        unlinked: bool,
    },

    // ---- properties ----
    /// JSON merge patch (RFC 7386) over the clip's serialized form. `id`,
    /// `start`, `duration` and the kind tag cannot change.
    SetClipProps {
        id: ClipId,
        #[cfg_attr(feature = "specta", specta(type = specta_typescript::Unknown))]
        patch: serde_json::Value,
    },
    SetKeyframe {
        clip: ClipId,
        path: String,
        t: Time,
        value: KfValue,
        interp: Option<Interp>,
    },
    RemoveKeyframe {
        clip: ClipId,
        path: String,
        keyframe: KeyframeId,
    },
    MoveKeyframe {
        clip: ClipId,
        path: String,
        keyframe: KeyframeId,
        t: Time,
    },
    SetKeyframeInterp {
        clip: ClipId,
        path: String,
        keyframe: KeyframeId,
        interp: Interp,
    },
    ClearKeyframes {
        clip: ClipId,
        path: String,
    },
    SetSpeed {
        id: ClipId,
        speed: Speed,
        /// Leave linked clips alone.
        #[serde(default)]
        unlinked: bool,
    },
    SetTransition {
        clip: ClipId,
        transition: Option<Transition>,
    },
    ApplyTransitionToAll {
        track: TrackId,
        transition: Transition,
    },

    // ---- structure ----
    Group {
        ids: Vec<ClipId>,
    },
    Ungroup {
        group: GroupId,
    },
    CreateCompound {
        ids: Vec<ClipId>,
    },
    /// Adds a multicam group and one segment clip spanning all its angles at
    /// `at` (optionally replacing the source clips), plus a master audio clip
    /// from `audio_angle`.
    CreateMulticam {
        group: MulticamGroup,
        at: Time,
        track: TrackTarget,
        audio_angle: Option<u32>,
        #[serde(default)]
        replace: Vec<ClipId>,
    },
    /// Shows `angle` in a multicam segment. With `at` strictly inside the
    /// clip, the clip is cut there and only the right part switches.
    SwitchAngle {
        clip: ClipId,
        angle: u32,
        at: Option<Time>,
    },
    ExplodeCompound {
        id: ClipId,
    },
    SeparateAudio {
        id: ClipId,
    },
    SetEnabled {
        ids: Vec<ClipId>,
        enabled: bool,
    },
    Freeze {
        clip: ClipId,
        at: Time,
        duration: Time,
        /// Leave linked clips alone.
        #[serde(default)]
        unlinked: bool,
    },
    Reverse {
        ids: Vec<ClipId>,
        /// Leave linked clips alone.
        #[serde(default)]
        unlinked: bool,
    },
    ReplaceClipMedia {
        clip: ClipId,
        media: MediaId,
    },
    PasteAttributes {
        ids: Vec<ClipId>,
        source: Box<Clip>,
        mask: AttrMask,
    },
    ApplyToAll {
        source: ClipId,
        mask: AttrMask,
    },

    // ---- tracks & markers ----
    AddTrack {
        kind: TrackKind,
        #[cfg_attr(feature = "specta", specta(type = Option<u32>))]
        index: Option<usize>,
    },
    RemoveTrack {
        id: TrackId,
    },
    SetTrackFlags {
        id: TrackId,
        flags: TrackFlags,
    },
    ReorderTrack {
        id: TrackId,
        #[cfg_attr(feature = "specta", specta(type = u32))]
        index: usize,
    },
    AddMarker {
        marker: Marker,
    },
    UpdateMarker {
        marker: Marker,
    },
    RemoveMarker {
        id: MarkerId,
    },

    // ---- project ----
    SetProjectSettings {
        settings: ProjectSettings,
    },
    /// Magnet/linkage toggles (not undoable).
    SetEditFlags {
        flags: EditFlags,
    },
    RenameProject {
        name: String,
    },
    AddPreset {
        preset: Preset,
    },
    RemovePreset {
        id: PresetId,
    },

    /// Name, folder, colour and marks of files in the media bin.
    SetMediaProps {
        ids: Vec<MediaId>,
        patch: MediaPatch,
    },
    SetBins {
        bins: Vec<crate::project::Bin>,
    },
    SetNotes {
        notes: String,
    },
    /// Fader, pan, effects and ducking of a track.
    SetTrackAudio {
        id: TrackId,
        audio: TrackAudio,
    },
    /// Runs a command on the timeline inside a compound clip. `path` leads
    /// from the outermost compound clip to the edited one.
    InCompound {
        path: Vec<ClipId>,
        command: Box<Command>,
    },

    /// Several commands as one undo step.
    Batch {
        label: String,
        commands: Vec<Command>,
    },
}

impl Command {
    /// Human readable label for the Edit menu.
    pub fn label(&self) -> String {
        let s = match self {
            Self::ImportMedia { .. } => "Import media",
            Self::RemoveMedia { .. } => "Remove media",
            Self::RelinkMedia { .. } => "Relink media",
            Self::UpdateMedia { .. } => "Update media",
            Self::InsertClips { .. } => "Add clip",
            Self::MoveClips { .. } => "Move clips",
            Self::TrimClip { .. } => "Trim clip",
            Self::RollEdit { .. } => "Roll edit",
            Self::SlideClip { .. } => "Slide clip",
            Self::PasteClips { .. } => "Paste",
            Self::DeleteRange { .. } => "Delete range",
            Self::InsertTime { .. } => "Insert time",
            Self::CloseGaps { .. } => "Close gaps",
            Self::SplitCaption { .. } => "Split caption",
            Self::SetTimes { .. } => "Change times",
            Self::MergeCaptions { .. } => "Merge captions",
            Self::SlipClip { .. } => "Slip clip",
            Self::Split { .. } => "Split",
            Self::DeleteClips { .. } => "Delete",
            Self::DeleteLeft { .. } => "Delete left",
            Self::DeleteRight { .. } => "Delete right",
            Self::SetClipProps { .. } => "Change properties",
            Self::SetKeyframe { .. } => "Add keyframe",
            Self::RemoveKeyframe { .. } => "Remove keyframe",
            Self::MoveKeyframe { .. } => "Move keyframe",
            Self::SetKeyframeInterp { .. } => "Change easing",
            Self::ClearKeyframes { .. } => "Clear keyframes",
            Self::SetSpeed { .. } => "Change speed",
            Self::SetTransition { .. } => "Change transition",
            Self::ApplyTransitionToAll { .. } => "Apply transition to all",
            Self::Group { .. } => "Group",
            Self::Ungroup { .. } => "Ungroup",
            Self::CreateCompound { .. } => "Create compound clip",
            Self::CreateMulticam { .. } => "Create multicam clip",
            Self::SwitchAngle { .. } => "Switch angle",
            Self::ExplodeCompound { .. } => "Undo compound clip",
            Self::SeparateAudio { .. } => "Separate audio",
            Self::SetEnabled { .. } => "Deactivate clip",
            Self::Freeze { .. } => "Freeze frame",
            Self::Reverse { .. } => "Reverse",
            Self::ReplaceClipMedia { .. } => "Replace clip",
            Self::PasteAttributes { .. } => "Paste attributes",
            Self::ApplyToAll { .. } => "Apply to all",
            Self::AddTrack { .. } => "Add track",
            Self::RemoveTrack { .. } => "Delete track",
            Self::SetTrackFlags { .. } => "Change track",
            Self::ReorderTrack { .. } => "Reorder track",
            Self::AddMarker { .. } => "Add marker",
            Self::UpdateMarker { .. } => "Edit marker",
            Self::RemoveMarker { .. } => "Remove marker",
            Self::SetProjectSettings { .. } => "Project settings",
            Self::SetEditFlags { .. } => "Toggle",
            Self::RenameProject { .. } => "Rename project",
            Self::AddPreset { .. } => "Save preset",
            Self::RemovePreset { .. } => "Remove preset",
            Self::SetMediaProps { .. } => "Organize media",
            Self::SetBins { .. } => "Edit folders",
            Self::SetNotes { .. } => "Edit notes",
            Self::SetTrackAudio { .. } => "Mix track",
            Self::InCompound { command, .. } => return command.label(),
            Self::Batch { label, .. } => return label.clone(),
        };
        s.to_owned()
    }

    /// Whether the command concerns the project and not one timeline.
    pub fn is_project_wide(&self) -> bool {
        matches!(
            self,
            Self::ImportMedia { .. }
                | Self::RemoveMedia { .. }
                | Self::RelinkMedia { .. }
                | Self::UpdateMedia { .. }
                | Self::SetMediaProps { .. }
                | Self::SetBins { .. }
                | Self::SetNotes { .. }
                | Self::RenameProject { .. }
                | Self::AddPreset { .. }
                | Self::RemovePreset { .. }
                | Self::SetProjectSettings { .. }
        )
    }

    /// Whether the command creates an undo entry.
    pub fn is_undoable(&self) -> bool {
        if let Self::InCompound { command, .. } = self {
            return command.is_undoable();
        }
        !matches!(
            self,
            Self::ImportMedia { .. }
                | Self::UpdateMedia { .. }
                | Self::SetEditFlags { .. }
                | Self::RenameProject { .. }
        )
    }
}
