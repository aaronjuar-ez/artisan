import ArtisanCore

extension RoastAnalysis {
    /// Index of the sample whose time is closest to `time` (seconds, same base as
    /// `series.timeS`). nil when there are no samples or `time` is not finite.
    /// Assumes `series.timeS` is ascending.
    public func sampleIndex(nearestTo time: Double) -> Int? {
        let times = series.timeS
        guard time.isFinite, !times.isEmpty else { return nil }
        // Binary search for the first index whose time is >= `time`.
        var lo = 0
        var hi = times.count - 1
        while lo < hi {
            let mid = (lo + hi) / 2
            if times[mid] < time {
                lo = mid + 1
            } else {
                hi = mid
            }
        }
        if lo == 0 { return 0 }
        let before = lo - 1
        return (time - times[before]) <= (times[lo] - time) ? before : lo
    }
}
