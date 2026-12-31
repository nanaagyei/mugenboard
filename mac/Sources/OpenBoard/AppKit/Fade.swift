/// How far a fade has come, from 0 to 1. It follows the clock, but one step never takes more than a
/// quarter of it: when the app is busy as the fade starts (laying out what fades in), the time would be up
/// before the first step, and it would show all at once.
nonisolated struct Fade {
    let duration: Double
    private var last: Double
    private var progress = 0.0

    init(duration: Double, start: Double) {
        self.duration = duration
        last = start
    }

    mutating func progress(at now: Double) -> Double {
        progress = min(progress + min(max(now - last, 0) / duration, 0.25), 1)
        last = now
        return progress
    }
}
