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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::MIN_POINT_GAP;
    use artisan_designer::DesignerOptions;

    /// x: -200..1000 over 1200 px; y: 0..250 over 250 px (screen y down).
    fn map() -> ViewMap {
        ViewMap::new((-200.0, 1000.0), (0.0, 250.0), [0.0, 0.0, 1200.0, 250.0])
    }

    /// Full roast with every landmark, Celsius, default options.
    fn editor() -> Editor {
        Editor::new(Designer::new_default('C', true, true, DesignerOptions::default()).unwrap())
    }

    /// Zone used by the tests: the temperature band.
    const ZONE: (f64, f64) = (100.0, 240.0);

    fn px(e: &Editor, index: usize, et: bool) -> [f32; 2] {
        let d = e.designer();
        let y = if et { d.temp1[index] } else { d.temp2[index] };
        map().to_px(d.timex[index], y)
    }

    fn assert_sorted(e: &Editor) {
        let t = &e.designer().timex;
        assert!(t.windows(2).all(|w| w[1] - w[0] >= MIN_POINT_GAP - 1e-9), "{t:?}");
        assert_eq!(t.len(), e.designer().temp1.len());
        assert_eq!(t.len(), e.designer().temp2.len());
    }

    #[test]
    fn default_designer_has_all_landmarks() {
        let e = editor();
        assert_eq!(e.landmark_count(), NUM_LANDMARKS);
        assert_eq!(e.landmark_index(0), Some(0));
        assert_eq!(e.charge_time(), 0.0);
        assert_eq!(e.landmark_rel_time(6), Some(780.0));
    }

    #[test]
    fn hit_test_finds_et_and_bt_points_only() {
        let e = editor();
        let i = 3;
        assert_eq!(e.hit_test(&map(), px(&e, i, true)), Some(Hit { index: i, et: true }));
        assert_eq!(e.hit_test(&map(), px(&e, i, false)), Some(Hit { index: i, et: false }));
        // a point a few pixels away still counts, far away does not
        let p = px(&e, i, true);
        assert!(e.hit_test(&map(), [p[0] + 3.0, p[1]]).is_some());
        assert!(e.hit_test(&map(), [p[0] + 40.0, p[1] + 40.0]).is_none());
    }

    #[test]
    fn drag_moves_point_and_value_with_grab_offset() {
        let mut e = editor();
        let i = 3;
        let (x0, y0) = (e.designer().timex[i], e.designer().temp1[i]);
        // press a few pixels off the point; the point must not jump under the pointer
        let p = px(&e, i, true);
        assert!(e.begin_drag(&map(), [p[0] + 2.0, p[1]]));
        assert!(e.is_dragging());
        // move by +30 s and -5 degrees in plot units
        let target = map().to_px(x0 + 30.0, y0 - 5.0);
        e.drag_to(&map(), [target[0] + 2.0, target[1]], ZONE);
        let d = e.designer();
        assert!((d.timex[i] - (x0 + 30.0)).abs() < 1e-3, "{}", d.timex[i]);
        assert!((d.temp1[i] - (y0 - 5.0)).abs() < 1e-3, "{}", d.temp1[i]);
        // BT at the same control point is untouched in value, but shares the time
        assert_eq!(d.temp2[i], e.designer().temp2[i]);
        e.end_drag();
        assert!(!e.is_dragging());
        // moves after the drag ends do nothing
        let before = e.designer().clone();
        e.drag_to(&map(), map().to_px(900.0, 200.0), ZONE);
        assert_eq!(&before, e.designer());
    }

    #[test]
    fn drag_stops_at_neighbours_and_keeps_order() {
        let mut e = editor();
        let i = 3;
        let next = e.designer().timex[i + 1];
        assert!(e.begin_drag(&map(), px(&e, i, false)));
        // far past the next point: clamped to just before it
        e.drag_to(&map(), map().to_px(next + 500.0, 174.0), ZONE);
        assert!((e.designer().timex[i] - (next - MIN_POINT_GAP)).abs() < 1e-3);
        assert_sorted(&e);
        // back past the previous point: clamped just after it
        let prev = e.designer().timex[i - 1];
        e.drag_to(&map(), map().to_px(prev - 500.0, 174.0), ZONE);
        assert!((e.designer().timex[i] - (prev + MIN_POINT_GAP)).abs() < 1e-3);
        assert_sorted(&e);
        e.end_drag();
    }

    #[test]
    fn drag_value_is_kept_in_temperature_zone() {
        let mut e = editor();
        let i = 3;
        assert!(e.begin_drag(&map(), px(&e, i, true)));
        e.drag_to(&map(), map().to_px(e.designer().timex[i], 900.0), ZONE);
        assert!((e.designer().temp1[i] - ZONE.1).abs() < 1e-9);
        e.drag_to(&map(), map().to_px(e.designer().timex[i], -900.0), ZONE);
        assert!((e.designer().temp1[i] - ZONE.0).abs() < 1e-9);
    }

    #[test]
    fn press_on_empty_space_starts_no_drag() {
        let mut e = editor();
        assert!(!e.begin_drag(&map(), [5.0, 5.0]));
        assert!(!e.is_dragging());
    }

    #[test]
    fn dragging_a_landmark_keeps_it_on_its_event_and_in_order() {
        let mut e = editor();
        let dry = e.landmark_index(1).unwrap();
        let fcs = e.landmark_index(2).unwrap();
        let before_ti = e.designer().timeindex;
        assert!(e.begin_drag(&map(), px(&e, dry, true)));
        // try to drag DRY END past FC START
        let target_x = e.designer().timex[fcs] + 200.0;
        e.drag_to(&map(), map().to_px(target_x, e.designer().temp1[dry]), ZONE);
        e.end_drag();
        assert_eq!(e.designer().timeindex, before_ti, "landmark indices unchanged");
        let dry_t = e.designer().timex[e.landmark_index(1).unwrap()];
        let fcs_t = e.designer().timex[e.landmark_index(2).unwrap()];
        assert!(dry_t < fcs_t, "DRY END {dry_t} must stay before FC START {fcs_t}");
        assert_sorted(&e);
    }

    #[test]
    fn add_inserts_between_points_in_temperature_zone() {
        let mut e = editor();
        let n = e.designer().timex.len();
        let dry_before = e.landmark_index(1).unwrap();
        // between the CHARGE-side point at 90 s and DRY END at 240 s
        let idx = e.add_at(&map(), map().to_px(200.0, 200.0), ZONE).unwrap();
        assert_eq!(e.designer().timex.len(), n + 1);
        assert!((e.designer().timex[idx] - 200.0).abs() < 1e-3);
        assert_eq!(e.landmark_index(1), Some(dry_before + 1), "DRY END shifted with the insert");
        assert_sorted(&e);
        assert!(e.curves().is_ok());
    }

    #[test]
    fn add_in_ror_band_or_too_close_is_refused() {
        let mut e = editor();
        let n = e.designer().timex.len();
        assert_eq!(
            e.add_at(&map(), map().to_px(200.0, 50.0), ZONE),
            Err(EditError::OutsideTemperatureArea)
        );
        let dry_t = e.designer().timex[e.landmark_index(1).unwrap()];
        assert_eq!(e.add_at(&map(), map().to_px(dry_t + 3.0, 200.0), ZONE), Err(EditError::TooClose));
        assert_eq!(e.designer().timex.len(), n);
    }

    #[test]
    fn add_before_first_point_moves_charge_index() {
        let mut e = editor();
        let charge_before = e.landmark_index(0).unwrap();
        let idx = e.add_at(&map(), map().to_px(-100.0, 200.0), (0.0, 250.0)).unwrap();
        assert_eq!(idx, 0);
        assert_eq!(e.landmark_index(0), Some(charge_before + 1));
        // CHARGE stays on its original point, which is now behind the new first point
        assert_eq!(e.charge_time(), 0.0);
        assert!((e.designer().timex[0] + 100.0).abs() < 1e-3);
        assert_sorted(&e);
    }

    #[test]
    fn add_after_last_point_appends() {
        let mut e = editor();
        let last = e.designer().timex.len();
        let idx = e.add_at(&map(), map().to_px(1100.0 - 0.0, 200.0), ZONE).unwrap();
        assert_eq!(idx, last);
        assert_eq!(e.designer().timex.len(), last + 1);
    }

    #[test]
    fn remove_drops_plain_point_and_shifts_landmarks() {
        let mut e = editor();
        let n = e.designer().timex.len();
        let ti_before = e.designer().timeindex;
        // point 3 (360 s) is not a landmark
        assert!(!ti_before.contains(&3));
        assert_eq!(e.remove_index(3), Ok(()));
        assert_eq!(e.designer().timex.len(), n - 1);
        for (after, before) in e.designer().timeindex.iter().zip(ti_before) {
            if before > 3 {
                assert_eq!(*after, before - 1);
            } else {
                assert_eq!(*after, before);
            }
        }
        assert_sorted(&e);
    }

    #[test]
    fn remove_landmark_unsets_it() {
        let mut e = editor();
        let dry = e.landmark_index(1).unwrap();
        assert_eq!(e.remove_index(dry), Ok(()));
        assert_eq!(e.landmark_index(1), None);
        assert_eq!(e.designer().timeindex[1], 0);
        assert_sorted(&e);
    }

    #[test]
    fn remove_refuses_charge_drop_and_last_point() {
        let mut e = editor();
        let drop = e.landmark_index(6).unwrap();
        let last = e.designer().timex.len() - 1;
        assert_eq!(e.remove_index(0), Err(EditError::LandmarkFixed));
        assert_eq!(e.remove_index(drop), Err(EditError::LandmarkFixed));
        assert_eq!(e.remove_index(last), Err(EditError::LastPoint));
        assert_eq!(e.remove_index(999), Err(EditError::NoPoint));
    }

    #[test]
    fn remove_at_uses_pointer_hit() {
        let mut e = editor();
        let n = e.designer().timex.len();
        assert_eq!(e.remove_at(&map(), [1.0, 1.0]), Err(EditError::NoPoint));
        assert_eq!(e.remove_at(&map(), px(&e, 3, true)), Ok(()));
        assert_eq!(e.designer().timex.len(), n - 1);
    }

    #[test]
    fn landmark_time_edit_is_clamped_and_reports_applied_value() {
        let mut e = editor();
        // DRY END sits before the point at 360 s, so 1000 s clamps to 360 - gap
        let applied = e.set_landmark_time(1, 1000.0).unwrap();
        assert!((applied - (360.0 - MIN_POINT_GAP)).abs() < 1e-3, "{applied}");
        assert_sorted(&e);
        // CHARGE cannot be edited here
        assert_eq!(e.set_landmark_time(0, 5.0), None);
        // unset landmark
        let dry = e.landmark_index(1).unwrap();
        e.remove_index(dry).unwrap();
        assert_eq!(e.set_landmark_time(1, 100.0), None);
    }

    #[test]
    fn landmark_temp_edit_is_clamped_to_zone() {
        let mut e = editor();
        assert_eq!(e.set_landmark_temp(2, true, 999.0, ZONE), Some(ZONE.1));
        assert_eq!(e.landmark_temp(2, true), Some(ZONE.1));
        assert_eq!(e.set_landmark_temp(2, false, f64::NAN, ZONE), None);
        assert_eq!(e.set_landmark_temp(7, false, 150.0, ZONE), e.landmark_index(7).map(|_| 150.0));
    }

    #[test]
    fn degree_is_clamped_to_one_to_five() {
        let mut e = editor();
        e.set_degree(true, 9);
        e.set_degree(false, 0);
        assert_eq!(e.designer().options.et_degree, 5);
        assert_eq!(e.designer().options.bt_degree, 1);
        assert!(e.curves().is_ok());
    }

    #[test]
    fn mode_switch_converts_points_and_is_reversible() {
        let mut e = editor();
        let c_et = e.designer().temp1[0];
        assert!(e.set_mode('F'));
        assert_eq!(e.designer().mode, 'F');
        assert!((e.designer().temp1[0] - (c_et * 9.0 / 5.0 + 32.0)).abs() < 1e-9);
        assert!(!e.set_mode('F'), "same mode changes nothing");
        assert!(!e.set_mode('K'), "unknown mode is refused");
        assert!(e.set_mode('C'));
        assert!((e.designer().temp1[0] - c_et).abs() < 1e-9);
    }

    #[test]
    fn reset_restores_default_and_keeps_optional_landmarks() {
        let mut e = Editor::new(Designer::new_default('C', false, true, DesignerOptions::default()).unwrap());
        e.set_degree(true, 2);
        e.set_landmark_temp(2, true, 200.0, ZONE);
        e.reset().unwrap();
        let fresh = Designer::new_default('C', false, true, DesignerOptions::default()).unwrap();
        assert_eq!(e.designer().timeindex[5], 0, "SC END stays off");
        assert_ne!(e.designer().timeindex[7], 0, "COOL stays on");
        assert_eq!(e.designer().timex, fresh.timex);
        assert_eq!(e.designer().temp1, fresh.temp1);
        assert_eq!(e.designer().options.et_degree, 2, "options are kept");
    }

    #[test]
    fn editor_curves_fit_after_mixed_edits() {
        let mut e = editor();
        e.add_at(&map(), map().to_px(600.0, 200.0), ZONE).unwrap();
        let plain = (0..e.designer().timex.len())
            .find(|&i| !e.designer().timeindex.contains(&(i as i64)))
            .expect("a plain point exists");
        e.remove_index(plain).unwrap();
        e.set_degree(false, 5);
        assert!(e.curves().is_ok());
        assert_sorted(&e);
    }
}
