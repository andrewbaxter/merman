use crate::{
    context::{
        AlignId,
        BrickId,
        Context,
        VisualId,
    },
    display::PIXELS_PER_MM,
    iteration::{
        TaskKind,
        TaskKindConcensusAlign,
    },
    spec::SpecAlignment,
};

pub struct Alignment {
    pub bricks: Vec<BrickId>,
    pub converse: f64,
    pub derived: Vec<AlignId>,
    pub kind: AlignmentKind,
}

pub enum AlignmentKind {
    Concensus(AlignmentKindConcensus),
    Relative(AlignmentKindRelative),
}

pub struct AlignmentKindConcensus {
    pub iteration_align: Option<crate::context::TaskId>,
}

pub struct AlignmentKindRelative {
    pub base: Option<AlignId>,
    pub base_key: String,
    pub collapse: bool,
    pub offset: f64,
}

impl Context {
    pub fn alignment_add_brick(&mut self, a: AlignId, b: BrickId) {
        self.aligns[a].bricks.push(b);
        if let AlignmentKind::Relative(AlignmentKindRelative { collapse: true, .. }) = &self.aligns[a].kind {
            if self.aligns[a].bricks.len() == 1 {
                self.alignment_changed(a);
            }
        }
    }

    pub fn alignment_changed(&mut self, a: AlignId) {
        if let AlignmentKind::Relative(relative) = &self.aligns[a].kind {
            let base_converse = relative.base.map(|b| self.aligns[b].converse).unwrap_or(0.);
            let offset = if relative.collapse && self.aligns[a].bricks.is_empty() {
                0.
            } else {
                relative.offset
            };
            self.aligns[a].converse = base_converse + offset;
        }
        for b in self.aligns[a].bricks.clone() {
            self.brick_layout_properties_changed(b);
        }
        for d in self.aligns[a].derived.clone() {
            self.alignment_changed(d);
        }
    }

    pub fn alignment_create(&mut self, spec: &SpecAlignment) -> AlignId {
        let (kind, converse) = match spec {
            SpecAlignment::Relative(r) => (AlignmentKind::Relative(AlignmentKindRelative {
                base_key: r.base.clone(),
                offset: r.offset * PIXELS_PER_MM,
                collapse: r.collapse,
                base: None,
            }), r.offset * PIXELS_PER_MM),
            SpecAlignment::Concensus(_) => (
                AlignmentKind::Concensus(AlignmentKindConcensus { iteration_align: None }),
                0.,
            ),
        };
        let id = self.aligns.len();
        self.aligns.push(Alignment {
            kind: kind,
            converse: converse,
            bricks: vec![],
            derived: vec![],
        });
        return id;
    }

    pub fn alignment_feedback(&mut self, a: AlignId, converse: f64) {
        if let AlignmentKind::Concensus(_) = &self.aligns[a].kind {
            if converse > self.aligns[a].converse {
                self.alignment_iteration_align(a);
            }
        }
    }

    fn alignment_iteration_align(&mut self, a: AlignId) {
        let AlignmentKind::Concensus(concensus) = &self.aligns[a].kind else {
            return;
        };
        if concensus.iteration_align.is_some() {
            return;
        }
        let task = self.add_iteration(TaskKind::ConcensusAlign(TaskKindConcensusAlign { align: a }), 0.);
        if let AlignmentKind::Concensus(concensus) = &mut self.aligns[a].kind {
            concensus.iteration_align = Some(task);
        }
    }

    pub fn alignment_remove_brick(&mut self, a: AlignId, b: BrickId) {
        self.aligns[a].bricks.retain(|x| *x != b);
        match &self.aligns[a].kind {
            AlignmentKind::Relative(AlignmentKindRelative { collapse: true, .. }) => {
                if self.aligns[a].bricks.is_empty() {
                    self.alignment_changed(a);
                }
            },
            AlignmentKind::Concensus(_) => {
                if self.bricks[b].pre_align_converse == self.aligns[a].converse {
                    self.alignment_iteration_align(a);
                }
            },
            _ => { },
        }
    }

    pub fn alignment_root(&mut self, a: AlignId, atom: VisualId) {
        let base_key = match &self.aligns[a].kind {
            AlignmentKind::Relative(relative) => relative.base_key.clone(),
            AlignmentKind::Concensus(_) => return,
        };
        let base = self.parent_find_alignment(atom, &base_key);
        if base == Some(a) {
            panic!("alignment parented to self");
        }
        if let AlignmentKind::Relative(relative) = &mut self.aligns[a].kind {
            relative.base = base;
        }
        if let Some(b) = base {
            self.aligns[b].derived.push(a);
        }
        self.alignment_changed(a);
    }

    pub fn concensus_align_destroyed(&mut self, a: AlignId) {
        if let AlignmentKind::Concensus(concensus) = &mut self.aligns[a].kind {
            concensus.iteration_align = None;
        }
    }

    pub fn run_concensus_align(&mut self, a: AlignId) -> bool {
        let old = self.aligns[a].converse;
        let mut max: f64 = 0.;
        for b in &self.aligns[a].bricks {
            max = max.max(self.bricks[*b].pre_align_converse);
        }
        self.aligns[a].converse = max;
        if old != max {
            self.alignment_changed(a);
        }
        return false;
    }
}
