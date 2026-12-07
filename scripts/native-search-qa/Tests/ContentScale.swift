import XCTest

/// Real finger taps for examples/content_scale_probe (launched by
/// scripts/check-native-search.py with its stderr captured). The fixture
/// decides every verdict. It finds an element on a screenshot and asks for a
/// tap there in its phase label, as `act-<n>-tap:<x>:<y>` in the window's
/// points; this test performs each numbered request once, until the label
/// says `done` or `failed`.
final class ContentScale: XCTestCase {
    let bundle = ProcessInfo.processInfo.environment["NATIVE_SEARCH_BUNDLE"]
        ?? "be.ohno.herdruikit.contentscaleprobe"

    func label(_ app: XCUIApplication) -> String? {
        let element = app.staticTexts.matching(identifier: "premise-phase").firstMatch
        return element.exists ? element.label : nil
    }

    func testContentScale() {
        continueAfterFailure = true
        let app = XCUIApplication(bundleIdentifier: bundle)
        app.activate()
        var last = 0
        var finished = false
        let deadline = Date().addingTimeInterval(800)
        while Date() < deadline {
            // The fixture exits after an assertion; nothing is left to do.
            if app.state == .notRunning {
                print("CONTENT_SCALE_QA fixture not running")
                break
            }
            guard let phase = label(app) else {
                Thread.sleep(forTimeInterval: 0.2)
                continue
            }
            if phase == "done" || phase == "failed" {
                print("CONTENT_SCALE_QA phase \(phase)")
                finished = phase == "done"
                break
            }
            let parts = phase.split(separator: "-")
            guard parts.count == 3, parts[0] == "act", let n = Int(parts[1]), n > last else {
                Thread.sleep(forTimeInterval: 0.1)
                continue
            }
            last = n
            let verb = parts[2].split(separator: ":")
            guard verb.count == 3, verb[0] == "tap", let x = Double(verb[1]), let y = Double(verb[2])
            else {
                print("CONTENT_SCALE_QA unknown request \(phase)")
                continue
            }
            print("CONTENT_SCALE_QA act \(n) tap \(x) \(y)")
            app.coordinate(withNormalizedOffset: .zero)
                .withOffset(CGVector(dx: x, dy: y)).tap()
        }
        XCTAssertTrue(finished, "fixture finished its requests")
    }
}
