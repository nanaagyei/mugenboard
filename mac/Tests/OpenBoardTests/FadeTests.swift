import XCTest
@testable import OpenBoard

final class FadeTests: XCTestCase {
    func testItEndsOnTime() {
        var fade = Fade(duration: 0.15, start: 10)
        XCTAssertEqual(fade.progress(at: 10.03), 0.2, accuracy: 0.001)
        XCTAssertEqual(fade.progress(at: 10.06), 0.4, accuracy: 0.001)
        for step in 3...6 { _ = fade.progress(at: 10 + Double(step) * 0.03) }
        XCTAssertEqual(fade.progress(at: 10.2), 1)
    }

    /// A Mac that was busy while the tip opened showed it all at once: the time was up before the first step.
    func testABusyMomentDoesNotSkipIt() {
        var fade = Fade(duration: 0.15, start: 10)
        let first = fade.progress(at: 10.5)
        XCTAssertGreaterThan(first, 0)
        XCTAssertLessThan(first, 0.5)
        let second = fade.progress(at: 11)
        XCTAssertGreaterThan(second, first)
        XCTAssertLessThan(second, 1)
    }
}
