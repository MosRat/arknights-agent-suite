use crate::RuntimeError;
use arknights_observe::{
    capture::CapturedFrame,
    vision::{
        Binding, FrameView, Patch, PortraitTemplate, Slot, SlotState, deployment_slots,
        portrait_candidates,
    },
};
use arknights_plan::{Direction, GridPos};
use serde::Serialize;
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DeploymentSource {
    Live,
    ReplayPrefix,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct DeploymentMeta {
    pub tile: GridPos,
    pub direction: Direction,
    pub deployed_frame: u64,
    pub source: DeploymentSource,
}

#[derive(Debug, Clone)]
pub enum DeployTarget {
    Name(String),
    Slot(usize),
}
#[derive(Debug, Clone)]
pub enum UnitTarget {
    Name(String),
    Tile(GridPos),
}

#[derive(Default, Clone)]
pub struct FieldRoster {
    deployed: BTreeMap<String, GridPos>,
    meta: BTreeMap<String, DeploymentMeta>,
    occupants: BTreeMap<GridPos, String>,
    bindings: BTreeMap<usize, String>,
    templates: Vec<PortraitTemplate>,
}
impl FieldRoster {
    pub fn deployed(&self) -> &BTreeMap<String, GridPos> {
        &self.deployed
    }
    pub fn deployed_meta(&self) -> &BTreeMap<String, DeploymentMeta> {
        &self.meta
    }
    pub fn occupant(&self, pos: GridPos) -> Option<&str> {
        self.occupants.get(&pos).map(String::as_str)
    }
    pub fn bind_slot(&mut self, index: usize, name: String) {
        self.bindings.retain(|_, n| *n != name);
        self.bindings.insert(index, name);
    }
    pub fn register_template(&mut self, template: PortraitTemplate) {
        self.templates.push(template);
    }
    pub fn slots(
        &self,
        frame: &CapturedFrame,
        scaler: f64,
        count: usize,
    ) -> Result<Vec<Slot>, RuntimeError> {
        let mut slots = deployment_slots(frame, scaler, count, &self.templates)
            .map_err(RuntimeError::Observe)?;
        for slot in &mut slots {
            if let Some(name) = self.bindings.get(&slot.index) {
                slot.binding = Binding::Bound {
                    name: name.clone(),
                    confidence: 1.,
                };
            }
        }
        Ok(slots)
    }
    pub fn resolve_slot<'a>(
        &self,
        target: &DeployTarget,
        slots: &'a [Slot],
        frame: &CapturedFrame,
    ) -> Result<&'a Slot, RuntimeError> {
        let explicit = |i: usize| {
            slots
                .get(i)
                .filter(|s| !matches!(s.state, SlotState::Empty | SlotState::Cooling))
                .ok_or_else(|| RuntimeError::UnresolvedTarget(format!("{target:?}")))
        };
        let name = match target {
            DeployTarget::Slot(i) => return explicit(*i),
            DeployTarget::Name(name) => name,
        };
        if let Some((&i, _)) = self.bindings.iter().find(|(_, n)| *n == name) {
            return explicit(i);
        }
        let mut found = None;
        let view = FrameView::new(frame).map_err(RuntimeError::Observe)?;
        for slot in slots.iter().filter(|s| s.state == SlotState::Occupied) {
            match &slot.binding {
                Binding::Bound { name: n, .. } if n == name => {
                    if found.replace(slot).is_some() {
                        return Err(RuntimeError::AmbiguousSlot(name.clone()));
                    }
                }
                Binding::Ambiguous => {
                    if let Some(patch) = Patch::from_region(&view, slot.rect)
                        && portrait_candidates(&patch, &self.templates)
                            .iter()
                            .any(|(n, _)| *n == name)
                    {
                        return Err(RuntimeError::AmbiguousSlot(name.clone()));
                    }
                }
                _ => {}
            }
        }
        found.ok_or_else(|| RuntimeError::UnresolvedTarget(name.clone()))
    }
    pub(crate) fn check_deploy(&self, name: &str, pos: GridPos) -> Result<(), RuntimeError> {
        if self.deployed.contains_key(name) || self.occupants.contains_key(&pos) {
            return Err(RuntimeError::UnresolvedTarget(format!(
                "{name} or tile {pos:?} already deployed"
            )));
        }
        Ok(())
    }
    pub(crate) fn deploy_with_meta(
        &mut self,
        name: String,
        pos: GridPos,
        direction: Direction,
        deployed_frame: u64,
        source: DeploymentSource,
    ) -> Result<(), RuntimeError> {
        self.check_deploy(&name, pos)?;
        self.deployed.insert(name.clone(), pos);
        self.meta.insert(
            name.clone(),
            DeploymentMeta {
                tile: pos,
                direction,
                deployed_frame,
                source,
            },
        );
        self.occupants.insert(pos, name);
        Ok(())
    }
    pub(crate) fn retreat(&mut self, pos: GridPos) {
        if let Some(name) = self.occupants.remove(&pos) {
            self.deployed.remove(&name);
            self.meta.remove(&name);
        }
    }
    pub(crate) fn clear_field(&mut self) {
        self.deployed.clear();
        self.meta.clear();
        self.occupants.clear();
    }
    pub(crate) fn tile(&self, target: &UnitTarget) -> Result<GridPos, RuntimeError> {
        match target {
            UnitTarget::Tile(p) => Ok(*p),
            UnitTarget::Name(n) => self
                .deployed
                .get(n)
                .copied()
                .ok_or_else(|| RuntimeError::UnresolvedTarget(n.clone())),
        }
    }
}
