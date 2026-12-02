//! Editing rules for a [`Designer`]: dragging, adding and removing control points, and the
//! landmark and setting edits of the side column. Pointer positions arrive in screen pixels
//! and are mapped through a [`ViewMap`], so the rules can be tested without a window.

use crate::geometry::{
    can_insert_time, clamp_temp, clamp_time, convert_temp, nearest_within, ViewMap, HIT_RADIUS_PX,
};
use artisan_designer::{Curves, Designer, DesignerError, NUM_LANDMARKS};

/// A control point under the pointer. `et` says which of its two values was hit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hit {
    /// Index into the control points.
    pub index: usize,
    /// True for the ET value, false for BT.
    pub et: bool,
}

/// Why an edit was refused. The message is shown in the view's status line.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum EditError {
    /// New points must go in the temperature zone, not in the RoR band.
    #[error("points go in the temperature area")]
    OutsideTemperatureArea,
    /// A point would be closer than the minimum gap to a neighbour.
    #[error("too close to another point")]
    TooClose,
    /// CHARGE and DROP stay in place.
    #[error("CHARGE and DROP cannot be removed")]
    LandmarkFixed,
    /// The model cannot remove the last point.
    #[error("the last point cannot be removed")]
    LastPoint,
    /// Nothing is under the pointer.
    #[error("no point under the pointer")]
    NoPoint,
    /// The designer has no points to add to.
    #[error("the designer has no points")]
    Empty,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Drag {
    hit: Hit,
    /// Offset from the pointer to the point at the start of the drag, in plot units, so the
    /// point does not jump under the pointer.
    grab: (f64, f64),
}

/// A [`Designer`] plus the drag in progress.
#[derive(Debug, Clone, PartialEq)]
pub struct Editor {
    designer: Designer,
    drag: Option<Drag>,
}

impl Editor {
    /// Wraps a designer with no drag in progress.
    pub fn new(designer: Designer) -> Self {
        Editor { designer, drag: None }
    }

    /// The designer being edited.
    pub fn designer(&self) -> &Designer {
        &self.designer
    }

    /// True while a point is being dragged.
    pub fn is_dragging(&self) -> bool {
        self.drag.is_some()
    }

    /// Time of CHARGE in seconds, or 0 if CHARGE is unset. Times shown to the user are
    /// relative to it.
    pub fn charge_time(&self) -> f64 {
        let ti = self.designer.timeindex[0];
        if ti >= 0 {
            self.designer.timex.get(ti as usize).copied().unwrap_or(0.0)
        } else {
            0.0
        }
    }

    /// Control point index of a landmark, or `None` if it is not set.
    pub fn landmark_index(&self, landmark: usize) -> Option<usize> {
        let ti = *self.designer.timeindex.get(landmark)?;
        let set = if landmark == 0 { ti >= 0 } else { ti > 0 };
        let index = usize::try_from(ti).ok().filter(|_| set)?;
        (index < self.designer.timex.len()).then_some(index)
    }

    /// Time of a landmark relative to CHARGE, in seconds.
    pub fn landmark_rel_time(&self, landmark: usize) -> Option<f64> {
        let index = self.landmark_index(landmark)?;
        Some(self.designer.timex[index] - self.charge_time())
    }

    /// ET (`et == true`) or BT value of a landmark.
    pub fn landmark_temp(&self, landmark: usize, et: bool) -> Option<f64> {
        let index = self.landmark_index(landmark)?;
        let temps = if et { &self.designer.temp1 } else { &self.designer.temp2 };
        temps.get(index).copied()
    }

    /// Fits the curves of the current designer.
    pub fn curves(&self) -> Result<Curves, DesignerError> {
        self.designer.curves()
    }

    /// The control point under `pointer`, if any. The nearest value wins.
    pub fn hit_test(&self, map: &ViewMap, pointer: [f32; 2]) -> Option<Hit> {
        let d = &self.designer;
        let mut candidates = Vec::with_capacity(d.timex.len() * 2);
        for (i, &x) in d.timex.iter().enumerate() {
            candidates.push((map.to_px(x, d.temp1[i]), Hit { index: i, et: true }));
            candidates.push((map.to_px(x, d.temp2[i]), Hit { index: i, et: false }));
        }
        nearest_within(&candidates, pointer, HIT_RADIUS_PX)
    }

    /// Starts dragging the point under `press`. Returns `false` if no point is there.
    pub fn begin_drag(&mut self, map: &ViewMap, press: [f32; 2]) -> bool {
        let Some(hit) = self.hit_test(map, press) else {
            return false;
        };
        let (px, py) = map.to_data(press);
        let d = &self.designer;
        let (x, y) = (d.timex[hit.index], if hit.et { d.temp1[hit.index] } else { d.temp2[hit.index] });
        self.drag = Some(Drag { hit, grab: (x - px, y - py) });
        true
    }

    /// Moves the dragged point to the pointer, keeping it in its time limits and inside the
    /// temperature `zone`. Does nothing if no drag is in progress.
    pub fn drag_to(&mut self, map: &ViewMap, pointer: [f32; 2], zone: (f64, f64)) {
        let Some(drag) = self.drag else {
            return;
        };
        let i = drag.hit.index;
        if i >= self.designer.timex.len() {
            self.drag = None;
            return;
        }
        let (px, py) = map.to_data(pointer);
        let x = clamp_time(&self.designer.timex, i, px + drag.grab.0);
        let y = clamp_temp(py + drag.grab.1, zone);
        self.designer.move_point(i, x, y, drag.hit.et);
    }

    /// Ends the drag in progress, if any.
    pub fn end_drag(&mut self) {
        self.drag = None;
    }

    /// Adds a point at `pointer`. The point must lie in the temperature `zone` and keep the
    /// minimum gap to every other point. Returns the new point's index.
    pub fn add_at(&mut self, map: &ViewMap, pointer: [f32; 2], zone: (f64, f64)) -> Result<usize, EditError> {
        let (x, y) = map.to_data(pointer);
        if !(zone.0..=zone.1).contains(&y) {
            return Err(EditError::OutsideTemperatureArea);
        }
        if self.designer.timex.is_empty() {
            return Err(EditError::Empty);
        }
        if !can_insert_time(&self.designer.timex, x) {
            return Err(EditError::TooClose);
        }
        self.designer.add_point(x, y).ok_or(EditError::TooClose)
    }

    /// Removes the point under `pointer`.
    pub fn remove_at(&mut self, map: &ViewMap, pointer: [f32; 2]) -> Result<(), EditError> {
        let hit = self.hit_test(map, pointer).ok_or(EditError::NoPoint)?;
        self.remove_index(hit.index)
    }

    /// Removes control point `index`. CHARGE, DROP and the last point are kept. A landmark on
    /// the removed point is unset, as in Artisan.
    pub fn remove_index(&mut self, index: usize) -> Result<(), EditError> {
        let n = self.designer.timex.len();
        let ti = self.designer.timeindex;
        if index >= n {
            return Err(EditError::NoPoint);
        }
        if index == 0 || ti[0] == index as i64 || ti[6] == index as i64 {
            return Err(EditError::LandmarkFixed);
        }
        if index + 1 >= n {
            return Err(EditError::LastPoint);
        }
        let x = self.designer.timex[index];
        if self.designer.remove_point(x) {
            Ok(())
        } else {
            Err(EditError::NoPoint)
        }
    }

    /// Sets the time of a landmark, relative to CHARGE. CHARGE itself cannot be moved here.
    /// Returns the time actually applied after the limits, or `None` if the landmark is unset.
    pub fn set_landmark_time(&mut self, landmark: usize, rel_seconds: f64) -> Option<f64> {
        if landmark == 0 {
            return None;
        }
        let index = self.landmark_index(landmark)?;
        let charge = self.charge_time();
        let x = clamp_time(&self.designer.timex, index, rel_seconds + charge);
        let y = self.designer.temp1[index];
        self.designer.move_point(index, x, y, true);
        Some(self.designer.timex[index] - charge)
    }

    /// Sets the ET or BT value of a landmark, kept inside the temperature `zone`. Returns the
    /// value applied, or `None` if the landmark is unset or the value is not finite.
    pub fn set_landmark_temp(&mut self, landmark: usize, et: bool, value: f64, zone: (f64, f64)) -> Option<f64> {
        let index = self.landmark_index(landmark)?;
        if !value.is_finite() {
            return None;
        }
        let v = clamp_temp(value, zone);
        if et {
            self.designer.temp1[index] = v;
        } else {
            self.designer.temp2[index] = v;
        }
        Some(v)
    }

    /// Sets the requested spline degree for ET or BT, clamped to 1 to 5.
    pub fn set_degree(&mut self, et: bool, degree: usize) {
        let degree = degree.clamp(1, 5);
        if et {
            self.designer.options.et_degree = degree;
        } else {
            self.designer.options.bt_degree = degree;
        }
    }

    /// Switches between `'C'` and `'F'`, converting every control point. Returns `false` if
    /// nothing changed.
    pub fn set_mode(&mut self, mode: char) -> bool {
        let from = self.designer.mode;
        if mode == from || !matches!(mode, 'C' | 'F') {
            return false;
        }
        let d = &mut self.designer;
        for v in d.temp1.iter_mut().chain(d.temp2.iter_mut()) {
            *v = convert_temp(*v, from, mode);
        }
        d.mode = mode;
        true
    }

    /// Replaces the designer with the default roast in the same mode and options. The SC END and
    /// COOL landmarks stay enabled or disabled as they are now.
    pub fn reset(&mut self) -> Result<(), DesignerError> {
        let ti = self.designer.timeindex;
        let include_sce = ti[5] != 0;
        let include_cool = ti[7] != 0;
        self.designer = Designer::new_default(self.designer.mode, include_sce, include_cool, self.designer.options)?;
        self.drag = None;
        Ok(())
    }

    /// Number of landmarks in use, for checking the side column.
    pub fn landmark_count(&self) -> usize {
        (0..NUM_LANDMARKS).filter(|&i| self.landmark_index(i).is_some()).count()
    }
}
