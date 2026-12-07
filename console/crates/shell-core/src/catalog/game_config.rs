use super::{existing, invalid, Catalog};
use crate::{
    error::{CoreError, ErrorCode},
    ids::{GameId, SessionId},
    ports::{DisplayCapabilities, DisplayRequest, StorageFs},
    storage_io::{self, Document, LoadedDocument},
};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, path::Path};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SemanticMode {
    pub width: u32,
    pub height: u32,
    pub refresh_numerator: u32,
    pub refresh_denominator: u32,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DisplayConfig {
    pub display_key: String,
    pub mode: Option<SemanticMode>,
    pub hdr: Option<bool>,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ControllerConfig {
    pub swap_confirm_back: bool,
    pub deadzone: f32,
    pub rumble_strength: f32,
}
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GamePerfLevel {
    #[default]
    Global,
    Off,
    Fps,
    Standard,
    Detail,
}
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct GameConfig {
    pub auto_apply: bool,
    pub display: Option<DisplayConfig>,
    pub controller: Option<ControllerConfig>,
    pub launch_arguments: Vec<String>,
    pub perf_level: GamePerfLevel,
}
impl GameConfig {
    fn validate(&self) -> Result<(), CoreError> {
        if let Some(d) = &self.display {
            if d.display_key.is_empty()
                || d.mode.as_ref().is_some_and(|m| {
                    m.width == 0
                        || m.height == 0
                        || m.refresh_numerator == 0
                        || m.refresh_denominator == 0
                })
            {
                return Err(invalid("Invalid display configuration"));
            }
        }
        if let Some(c) = &self.controller {
            if !c.deadzone.is_finite()
                || !(0.0..=1.0).contains(&c.deadzone)
                || !c.rumble_strength.is_finite()
                || !(0.0..=1.0).contains(&c.rumble_strength)
            {
                return Err(invalid("Invalid controller configuration"));
            }
        }
        Ok(())
    }
}
pub fn get_config(catalog: &Catalog, id: &GameId) -> Result<GameConfig, CoreError> {
    if !catalog.facts.contains_key(id) {
        return Err(super::missing("Game not found"));
    }
    Ok(catalog
        .overrides
        .get(id)
        .map(|o| o.config.clone())
        .unwrap_or_default())
}
pub fn save_config(
    catalog: &mut Catalog,
    id: &GameId,
    config: GameConfig,
) -> Result<(), CoreError> {
    config.validate()?;
    existing(catalog, id)?.config = config;
    Ok(())
}
/// Resolve stable display identity and semantic mode to the current platform IDs.
pub fn resolve_display(
    config: &DisplayConfig,
    capabilities: &DisplayCapabilities,
) -> (Option<DisplayRequest>, Vec<String>) {
    let Some(display) = capabilities
        .displays
        .iter()
        .find(|d| d.display_key == config.display_key)
    else {
        return (None, vec!["Configured display is unavailable".into()]);
    };
    let mut diagnostics = vec![];
    let mode_id = config.mode.as_ref().and_then(|m| {
        let found = display.modes.iter().find(|v| {
            v.width == m.width
                && v.height == m.height
                && v.refresh_numerator == m.refresh_numerator
                && v.refresh_denominator == m.refresh_denominator
        });
        if found.is_none() {
            diagnostics.push("Configured display mode is unavailable".into());
        }
        found.map(|v| v.id.clone())
    });
    let hdr = if config.hdr.is_some() && !capabilities.capabilities.hdr_writable {
        diagnostics.push("HDR is unavailable or cannot be changed".into());
        None
    } else {
        config.hdr
    };
    if mode_id.is_none() && hdr.is_none() {
        (None, diagnostics)
    } else {
        (
            Some(DisplayRequest {
                display_id: display.id.clone(),
                mode_id,
                hdr,
            }),
            diagnostics,
        )
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OverrideField {
    DisplayMode,
    Hdr,
    Controller,
    PerfLevel,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "value", rename_all = "snake_case")]
pub enum OverrideValue {
    DisplayMode {
        display_key: String,
        mode: SemanticMode,
    },
    Hdr {
        display_key: String,
        enabled: bool,
    },
    Controller(ControllerConfig),
    PerfLevel(GamePerfLevel),
}
impl OverrideValue {
    fn matches(&self, field: OverrideField) -> bool {
        matches!(
            (self, field),
            (Self::DisplayMode { .. }, OverrideField::DisplayMode)
                | (Self::Hdr { .. }, OverrideField::Hdr)
                | (Self::Controller(_), OverrideField::Controller)
                | (Self::PerfLevel(_), OverrideField::PerfLevel)
        )
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApplyStatus {
    Pending,
    Applied,
    NotApplied,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OverrideEntry {
    pub original: OverrideValue,
    pub intended: OverrideValue,
    pub status: ApplyStatus,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ActiveOverrides {
    pub schema: u32,
    pub transaction_id: String,
    pub session_id: SessionId,
    pub game_id: GameId,
    pub fields: BTreeMap<OverrideField, OverrideEntry>,
}
impl Document for ActiveOverrides {
    fn schema(&self) -> u32 {
        self.schema
    }
}
#[derive(Debug, Clone, PartialEq)]
pub struct RestorePlan {
    pub changes: BTreeMap<OverrideField, OverrideValue>,
    pub already_original: Vec<OverrideField>,
    pub unresolved: Vec<OverrideField>,
}
impl RestorePlan {
    pub fn require_resolved(&self) -> Result<(), CoreError> {
        if self.unresolved.is_empty() {
            Ok(())
        } else {
            Err(CoreError::new(
                ErrorCode::Io,
                "Override restoration has unresolved fields",
                true,
            ))
        }
    }
}
/// Must finish this durable write before attempting any system change.
pub fn prepare_overrides(
    fs: &dyn StorageFs,
    path: &Path,
    transaction_id: String,
    session_id: SessionId,
    game_id: GameId,
    values: BTreeMap<OverrideField, (OverrideValue, OverrideValue)>,
) -> Result<ActiveOverrides, CoreError> {
    if transaction_id.is_empty()
        || session_id.0.is_empty()
        || game_id.0.is_empty()
        || values.is_empty()
    {
        return Err(invalid("Invalid override transaction"));
    }
    if !matches!(
        storage_io::load_document::<ActiveOverrides>(fs, path, 1)?,
        LoadedDocument::Missing
    ) {
        return Err(CoreError::new(
            ErrorCode::FileBusy,
            "An override transaction already exists",
            true,
        ));
    }
    let mut fields = BTreeMap::new();
    for (field, (original, intended)) in values {
        if !original.matches(field) || !intended.matches(field) {
            return Err(invalid("Override field type mismatch"));
        }
        if original != intended {
            fields.insert(
                field,
                OverrideEntry {
                    original,
                    intended,
                    status: ApplyStatus::Pending,
                },
            );
        }
    }
    if fields.is_empty() {
        return Err(invalid("No override changes"));
    }
    let active = ActiveOverrides {
        schema: 1,
        transaction_id,
        session_id,
        game_id,
        fields,
    };
    storage_io::save_document(fs, path, &active)?;
    Ok(active)
}
/// A failed persist leaves the prior Pending record intact for startup reconciliation.
pub fn record_apply_result(
    fs: &dyn StorageFs,
    path: &Path,
    active: &mut ActiveOverrides,
    field: OverrideField,
    applied: bool,
) -> Result<(), CoreError> {
    let mut next = active.clone();
    let entry = next
        .fields
        .get_mut(&field)
        .ok_or_else(|| invalid("Unknown override field"))?;
    if entry.status != ApplyStatus::Pending {
        return Err(invalid("Override field already recorded"));
    }
    entry.status = if applied {
        ApplyStatus::Applied
    } else {
        ApplyStatus::NotApplied
    };
    storage_io::save_document(fs, path, &next)?;
    *active = next;
    Ok(())
}
/// Observe current values even for pending records: a crash can occur after applying but before the receipt is saved.
pub fn restore_plan(
    active: &ActiveOverrides,
    observed: &BTreeMap<OverrideField, OverrideValue>,
) -> RestorePlan {
    let mut plan = RestorePlan {
        changes: BTreeMap::new(),
        already_original: vec![],
        unresolved: vec![],
    };
    for (field, entry) in &active.fields {
        if entry.status == ApplyStatus::NotApplied {
            plan.already_original.push(*field);
            continue;
        }
        match observed.get(field) {
            Some(current) if current == &entry.original => plan.already_original.push(*field),
            Some(current) if current == &entry.intended => {
                plan.changes.insert(*field, entry.original.clone());
            }
            _ => plan.unresolved.push(*field),
        }
    }
    plan
}
/// Remove one restored entry only after reading back the original value. An unsuccessful restore remains durable.
pub fn record_restore_result(
    fs: &dyn StorageFs,
    path: &Path,
    active: &mut ActiveOverrides,
    field: OverrideField,
    observed: Option<&OverrideValue>,
) -> Result<(), CoreError> {
    let entry = active
        .fields
        .get(&field)
        .ok_or_else(|| invalid("Unknown override field"))?;
    if entry.status != ApplyStatus::NotApplied && observed != Some(&entry.original) {
        return Err(CoreError::new(
            ErrorCode::Io,
            "Override restoration is incomplete",
            true,
        ));
    }
    let mut next = active.clone();
    next.fields.remove(&field);
    if next.fields.is_empty() {
        // Repair a missing or corrupt primary first: deleting a recovered backup
        // while the primary is still corrupt would lose the only good record.
        storage_io::save_document(fs, path, active)?;
        let mut backup = path.as_os_str().to_owned();
        backup.push(".bak");
        match fs.remove_file(Path::new(&backup)) {
            Ok(()) => (),
            Err(e) if e.code == ErrorCode::NotFound => (),
            Err(e) => return Err(e),
        }
        fs.remove_file(path)?;
    } else {
        storage_io::save_document(fs, path, &next)?;
    }
    *active = next;
    Ok(())
}
