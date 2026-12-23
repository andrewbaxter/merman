use {
    crate::{
        context::{
            AlignId,
            BrickId,
            Context,
            CourseId,
            TaskId,
            Vector,
            VisualId,
        },
        visual::ExtendBrickResult,
    },
    std::{
        cmp::Ordering,
        collections::HashSet,
    },
};

#[derive(Default)]
pub struct IterationContext {
    pub expanded: HashSet<VisualId>,
}
pub struct P;

impl P {
    pub const COURSE_COMPACT: f64 = 165.;
    pub const COURSE_EXPAND: f64 = -95.;
    pub const COURSE_PLACE: f64 = 170.;
    pub const HOVER: f64 = 500.;
    pub const LAY_BRICKS: f64 = 150.;
    pub const WALL_ADJUST: f64 = 160.;
    pub const WALL_COMPACT: f64 = 110.;
    pub const WALL_CULL: f64 = -110.;
    pub const WALL_EXPAND: f64 = -100.;
}

pub struct QueueEntry {
    pub priority: f64,
    pub seq: u64,
    pub task: TaskId,
}

impl Eq for QueueEntry { }

impl Ord for QueueEntry {
    fn cmp(&self, other: &Self) -> Ordering {
        return self
            .priority
            .partial_cmp(&other.priority)
            .unwrap_or(Ordering::Equal)
            .then_with(|| other.seq.cmp(&self.seq));
    }
}

impl PartialEq for QueueEntry {
    fn eq(&self, other: &Self) -> bool {
        return self.seq == other.seq;
    }
}

impl PartialOrd for QueueEntry {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        return Some(self.cmp(other));
    }
}

pub struct Task {
    pub destroyed: bool,
    pub kind: TaskKind,
    pub priority: f64,
}

pub enum TaskKind {
    ConcensusAlign(TaskKindConcensusAlign),
    CourseCompact(TaskKindCourseCompact),
    CourseExpand(TaskKindCourseExpand),
    CoursePlace(TaskKindCoursePlace),
    Hover(TaskKindHover),
    LayBricks(TaskKindLayBricks),
    WallAdjust(TaskKindWallAdjust),
    WallCompact(TaskKindWallCompact),
    WallCull,
    WallExpand(TaskKindWallExpand),
}

pub struct TaskKindConcensusAlign {
    pub align: AlignId,
}

pub struct TaskKindCourseCompact {
    pub course: CourseId,
    pub skip: HashSet<VisualId>,
    pub skip_primitives: HashSet<VisualId>,
}

pub struct TaskKindCourseExpand {
    pub course: CourseId,
}

pub struct TaskKindCoursePlace {
    pub changed: HashSet<BrickId>,
    pub course: CourseId,
    pub remove_max_ascent: f64,
    pub remove_max_descent: f64,
}

pub struct TaskKindHover {
    pub at: Option<BrickId>,
    pub point: Option<Vector>,
}

pub struct TaskKindLayBricks {
    pub ends: Vec<BrickId>,
    pub starts: Vec<BrickId>,
}

pub struct TaskKindWallAdjust {
    pub backward: isize,
    pub forward: usize,
}

pub struct TaskKindWallCompact {
    pub at: usize,
    pub compact: Option<(HashSet<VisualId>, HashSet<VisualId>)>,
}

pub struct TaskKindWallExpand {
    pub at: usize,
    pub expanding: Option<CourseId>,
}

impl Context {
    pub fn add_iteration(&mut self, kind: TaskKind, priority: f64) -> TaskId {
        let id = self.tasks.len();
        self.tasks.push(Some(Task {
            kind: kind,
            priority: priority,
            destroyed: false,
        }));
        self.enqueue(id, priority);
        return id;
    }

    pub fn cornerstone_changed(&mut self, brick: BrickId) {
        for b in 0 .. self.bricks.len() {
            if self.bricks[b].attachments.contains(&crate::attachment::AttachmentRef::Cornerstone) {
                self.brick_remove_attachment(b, crate::attachment::AttachmentRef::Cornerstone);
            }
        }
        self.brick_add_attachment(brick, crate::attachment::AttachmentRef::Cornerstone);
    }

    fn enqueue(&mut self, id: TaskId, priority: f64) {
        self.task_seq += 1;
        self.queue.push(QueueEntry {
            priority: priority,
            seq: self.task_seq,
            task: id,
        });
        if !self.iteration_timer {
            self.iteration_timer = true;
            self.timer_requested = true;
        }
    }

    fn ensure_idle_lay_bricks(&mut self) -> TaskId {
        if let Some(t) = self.idle_lay_bricks {
            return t;
        }
        let t = self.add_iteration(TaskKind::LayBricks(TaskKindLayBricks {
            ends: vec![],
            starts: vec![],
        }), P::LAY_BRICKS);
        self.idle_lay_bricks = Some(t);
        return t;
    }

    pub fn flush_iteration(&mut self, limit: usize) {
        let start = self.environment.environment_now_ms();
        let mut iteration = IterationContext::default();
        for i in 0 .. limit {
            if i % 100 == 0 && self.environment.environment_now_ms() > start + 500. {
                break;
            }
            let Some(entry) = self.queue.pop() else {
                break;
            };
            let Some(task) = self.tasks[entry.task].as_ref() else {
                continue;
            };
            if task.destroyed {
                continue;
            }
            let task_id = entry.task;
            let iteration = &mut iteration;
            let again = 'run_task: {
                let kind = &self.tasks[task_id].as_ref().unwrap().kind;
                match kind {
                    TaskKind::CoursePlace(place) => {
                        let c = place.course;
                        break 'run_task self.run_course_place(task_id, c);
                    },
                    TaskKind::CourseCompact(compact) => {
                        let c = compact.course;
                        break 'run_task self.run_course_compact(task_id, c);
                    },
                    TaskKind::CourseExpand(expand) => {
                        let c = expand.course;
                        break 'run_task self.course_expand_step(c, iteration);
                    },
                    TaskKind::WallAdjust(_) => break 'run_task self.run_wall_adjust(task_id),
                    TaskKind::WallCompact(_) => break 'run_task self.run_wall_compact(task_id),
                    TaskKind::WallExpand(_) => break 'run_task self.run_wall_expand(task_id, iteration),
                    TaskKind::WallCull => break 'run_task self.run_wall_cull(),
                    TaskKind::LayBricks(_) => {
                        break 'run_task 'run_lay_bricks: {
                            for _ in 0 .. self.config.lay_brick_batch_size {
                                let (end, start) = match self.task_kind_mut(task_id) {
                                    Some(TaskKind::LayBricks(lay)) => {
                                        if lay.ends.is_empty() && lay.starts.is_empty() {
                                            break 'run_lay_bricks false;
                                        }
                                        (lay.ends.pop(), lay.starts.pop())
                                    },
                                    _ => unreachable!(),
                                };
                                let margin = self.transverse_edge * self.config.lay_beyond_view;
                                if let Some(end) = end {
                                    if self.bricks[end].alive &&
                                        self.bricks[end]
                                            .course
                                            .is_some_and(
                                                |c| self.courses[c].transverse_start <=
                                                    self.scroll + self.transverse_edge + margin,
                                            ) {
                                        let inter = self.bricks[end].inter;
                                        if let ExtendBrickResult::Brick(created) = self.brick_create_next(inter) {
                                            self.brick_add_after(end, created);
                                            self.cursor_brick_laid(created, true);
                                            if let Some(TaskKind::LayBricks(lay)) = self.task_kind_mut(task_id) {
                                                lay.ends.push(created);
                                            }
                                        }
                                    }
                                }
                                if let Some(start) = start {
                                    if self.bricks[start].alive &&
                                        self.bricks[start]
                                            .course
                                            .is_some_and(
                                                |c| self.course_transverse_edge(c) >= self.scroll - margin,
                                            ) {
                                        let inter = self.bricks[start].inter;
                                        if let ExtendBrickResult::Brick(created) = self.brick_create_previous(inter) {
                                            self.brick_add_before(start, created);
                                            self.cursor_brick_laid(created, false);
                                            if let Some(TaskKind::LayBricks(lay)) = self.task_kind_mut(task_id) {
                                                lay.starts.push(created);
                                            }
                                        }
                                    }
                                }
                            }
                            true
                        };
                    },
                    TaskKind::Hover(_) => {
                        let task_id = entry.task;
                        let (more, changed) = 'hover: {
                            let (point, at) = match self.task_kind_mut(task_id) {
                                Some(TaskKind::Hover(hover)) => (hover.point, hover.at),
                                _ => unreachable!(),
                            };
                            let Some(at) = at else {
                                break 'hover (false, false);
                            };
                            let Some(course) = self.bricks[at].course else {
                                break 'hover (false, false);
                            };
                            let Some(point) = point else {
                                self.hover_brick = None;
                                break 'hover (false, false);
                            };
                            let ci = self.courses[course].index;
                            if point.transverse < self.courses[course].transverse_start && ci > 0 {
                                let prev = self.wall.children[ci - 1];
                                let b = self.courses[prev].children[0];
                                if let Some(TaskKind::Hover(hover)) = self.task_kind_mut(task_id) {
                                    hover.at = Some(b);
                                }
                                (true, false)
                            } else if ci < self.wall.children.len() - 1 &&
                                point.transverse > self.courses[self.wall.children[ci + 1]].transverse_start {
                                let next = self.wall.children[ci + 1];
                                let b = self.courses[next].children[0];
                                if let Some(TaskKind::Hover(hover)) = self.task_kind_mut(task_id) {
                                    hover.at = Some(b);
                                }
                                (true, false)
                            } else {
                                let mut at = at;
                                while point.converse < self.brick_get_converse(at) && self.bricks[at].index > 0 {
                                    at = self.courses[course].children[self.bricks[at].index - 1];
                                }
                                while point.converse >= self.brick_converse_edge(at) &&
                                    self.bricks[at].index < self.courses[course].children.len() - 1 {
                                    at = self.courses[course].children[self.bricks[at].index + 1];
                                }
                                let old = self.hover;
                                let hover0 = self.brick_hover(at, point);
                                let hover_changed;
                                match hover0 {
                                    None => {
                                        hover_changed = old.is_some();
                                        self.hover = None;
                                    },
                                    Some((h, changed)) => {
                                        hover_changed = changed;
                                        self.hover = Some(h);
                                    },
                                }
                                if hover_changed {
                                    if let Some(o) = old {
                                        if self.hover != Some(o) {
                                            self.hoverable_clear(o);
                                        }
                                    }
                                }
                                self.hover_brick = Some(at);
                                if let Some(TaskKind::Hover(hover)) = self.task_kind_mut(task_id) {
                                    hover.at = Some(at);
                                }
                                (false, hover_changed)
                            }
                        };
                        if changed {
                            self.hover_changed();
                        }
                        break 'run_task more;
                    },
                    TaskKind::ConcensusAlign(concensus) => {
                        let a = concensus.align;
                        break 'run_task self.run_concensus_align(a);
                    },
                }
            };
            if again {
                self.enqueue(entry.task, entry.priority);
            } else {
                self.task_destroy(entry.task);
            }
        }
    }

    pub fn handle_timer(&mut self) {
        if self.iteration_pending {
            return;
        }
        self.iteration_pending = true;
        self.flush_iteration(1000);
        self.iteration_pending = false;
        self.iteration_timer = false;
        if !self.queue.is_empty() {
            self.iteration_timer = true;
            self.timer_requested = true;
        }
    }

    pub fn iteration_idle(&self) -> bool {
        return self.queue.is_empty();
    }

    pub fn mouse_exited(&mut self) {
        self.clear_hover();
    }

    pub fn mouse_moved(&mut self, point: Vector) {
        if self.hover_idle.is_none() {
            let at = match self.hover_brick {
                Some(b) => Some(b),
                None => self.wall.children.first().map(|c| self.courses[*c].children[0]),
            };
            let t = self.add_iteration(TaskKind::Hover(TaskKindHover {
                point: None,
                at: at,
            }), P::HOVER);
            self.hover_idle = Some(t);
        }
        let task = self.hover_idle.unwrap();
        let wall =
            Vector::new(
                point.converse - self.syntax.spec_root.pad.converse_start.round(),
                point.transverse + self.scroll.round(),
            );
        if let Some(TaskKind::Hover(hover)) = self.task_kind_mut(task) {
            hover.point = Some(wall);
        }
    }

    pub fn take_timer_request(&mut self) -> bool {
        return std::mem::take(&mut self.timer_requested);
    }

    pub fn task_destroy(&mut self, task: TaskId) {
        let Some(t) = self.tasks[task].as_mut() else {
            return;
        };
        assert!(!t.destroyed, "task destroyed twice");
        t.destroyed = true;
        let kind = std::mem::replace(&mut t.kind, TaskKind::WallAdjust(TaskKindWallAdjust {
            forward: 0,
            backward: 0,
        }));
        self.tasks[task] = None;
        match kind {
            TaskKind::CoursePlace(place) => {
                if self.courses[place.course].idle_place == Some(task) {
                    self.courses[place.course].idle_place = None;
                }
            },
            TaskKind::CourseCompact(compact) => {
                if self.courses[compact.course].idle_compact == Some(task) {
                    self.courses[compact.course].idle_compact = None;
                }
            },
            TaskKind::CourseExpand(expand) => {
                if self.courses[expand.course].idle_expand == Some(task) {
                    self.courses[expand.course].idle_expand = None;
                }
            },
            TaskKind::WallAdjust(_) => {
                if self.wall.idle_adjust == Some(task) {
                    self.wall.idle_adjust = None;
                }
            },
            TaskKind::WallCompact(_) => {
                if self.wall.idle_compact == Some(task) {
                    self.wall.idle_compact = None;
                }
            },
            TaskKind::WallExpand(_) => {
                if self.wall.idle_expand == Some(task) {
                    self.wall.idle_expand = None;
                }
            },
            TaskKind::WallCull => {
                if self.wall.idle_cull == Some(task) {
                    self.wall.idle_cull = None;
                }
            },
            TaskKind::LayBricks(_) => {
                if self.idle_lay_bricks == Some(task) {
                    self.idle_lay_bricks = None;
                }
            },
            TaskKind::Hover(_) => {
                if self.hover_idle == Some(task) {
                    self.hover_idle = None;
                }
            },
            TaskKind::ConcensusAlign(concensus) => self.concensus_align_destroyed(concensus.align),
        }
    }

    pub fn task_kind_mut(&mut self, task: TaskId) -> Option<&mut TaskKind> {
        return self.tasks[task].as_mut().map(|t| &mut t.kind);
    }

    pub fn trigger_idle_lay_bricks_after_end(&mut self, end: BrickId) {
        let t = self.ensure_idle_lay_bricks();
        if let Some(TaskKind::LayBricks(lay)) = self.task_kind_mut(t) {
            if !lay.ends.contains(&end) {
                lay.ends.push(end);
            }
        }
    }

    pub fn trigger_idle_lay_bricks_before_start(&mut self, start: BrickId) {
        let t = self.ensure_idle_lay_bricks();
        if let Some(TaskKind::LayBricks(lay)) = self.task_kind_mut(t) {
            if !lay.starts.contains(&start) {
                lay.starts.push(start);
            }
        }
    }

    pub fn trigger_idle_lay_bricks_lines(&mut self, primitive: VisualId, index: usize, add_count: usize) {
        let size = self.visual_primitive(primitive).lines.len();
        let line_brick = |ctx: &Context, i: usize| ctx.visual_primitive(primitive).lines[i].brick;
        if index > 0 {
            if let Some(previous) = line_brick(self, index - 1) {
                self.trigger_idle_lay_bricks_after_end(previous);
                return;
            }
            if index + add_count < size {
                let Some(next) = line_brick(self, index + add_count) else {
                    return;
                };
                self.trigger_idle_lay_bricks_before_start(next);
            } else {
                let Some(next) = self.parent_get_next_brick(primitive) else {
                    return;
                };
                self.trigger_idle_lay_bricks_before_start(next);
            }
        } else if index + add_count < size {
            if let Some(next) = line_brick(self, index + add_count) {
                self.trigger_idle_lay_bricks_before_start(next);
                return;
            }
            let Some(previous) = self.parent_get_previous_brick(primitive) else {
                return;
            };
            self.trigger_idle_lay_bricks_after_end(previous);
        } else {
            if let Some(previous) = self.parent_get_previous_brick(primitive) {
                self.trigger_idle_lay_bricks_after_end(previous);
                return;
            }
            let Some(next) = self.parent_get_next_brick(primitive) else {
                return;
            };
            self.trigger_idle_lay_bricks_before_start(next);
        }
    }

    pub fn trigger_idle_lay_bricks_outward(&mut self) {
        let Some(first_course) = self.wall.children.first().copied() else {
            return;
        };
        let last_course = *self.wall.children.last().unwrap();
        let first = self.courses[first_course].children[0];
        let last = *self.courses[last_course].children.last().unwrap();
        self.trigger_idle_lay_bricks_before_start(first);
        self.trigger_idle_lay_bricks_after_end(last);
    }
}
