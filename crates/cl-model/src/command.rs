//! Every project mutation is a [`Command`] (ADR-0005).

use crate::anim::Interp;
use crate::project::{EditFlags, MediaAsset, Preset, ProjectSettings};
use crate::props::Transition;
use crate::speed::Speed;
use crate::timeline::{Clip, Marker, MulticamGroup, TrackKind};
use cl_core::{ClipId, GroupId, KeyframeId, MarkerId, MediaId, PresetId, Time, TrackId, Vec2};
use serde::{Deserialize, Serialize};

/// Where inserted/moved clips go.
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
    pub name: Option<String>,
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
    },
    MoveClips {
        ids: Vec<ClipId>,
        delta: Time,
        track: Option<TrackTarget>,
    },
    #[serde(rename_all = "camelCase")]
    TrimClip {
        id: ClipId,
        edge: Edge,
        new_time: Time,
        ripple: bool,
    },
    RollEdit {
        left: ClipId,
        right: ClipId,
        cut: Time,
    },
    SlipClip {
        id: ClipId,
        delta: Time,
    },
    Split {
        time: Time,
        scope: SplitScope,
    },
    DeleteClips {
        ids: Vec<ClipId>,
        ripple: bool,
    },
    DeleteLeft {
        time: Time,
        ids: Vec<ClipId>,
    },
    DeleteRight {
        time: Time,
        ids: Vec<ClipId>,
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
    },
    Reverse {
        ids: Vec<ClipId>,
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
            Self::Batch { label, .. } => return label.clone(),
        };
        s.to_owned()
    }

    /// Whether the command creates an undo entry.
    pub fn is_undoable(&self) -> bool {
        !matches!(
            self,
            Self::ImportMedia { .. }
                | Self::UpdateMedia { .. }
                | Self::SetEditFlags { .. }
                | Self::RenameProject { .. }
        )
    }
}
