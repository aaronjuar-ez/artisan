import XCTest
import ArtisanCore

final class RoastRecordTests: XCTestCase {

    func testCodableRoundTripKeepsNaNDuration() throws {
        let original = RoastRecord(
            fileName: "guji.alog",
            title: "Guji Shakiso",
            roastDate: Date(timeIntervalSince1970: 1_700_000_000),
            importedAt: Date(timeIntervalSince1970: 1_700_000_500),
            durationSeconds: .nan,
            beans: "Guji",
            unitCode: "C",
            sourceFileName: "profile1.alog"
        )

        let data = try JSONEncoder().encode(original)
        let decoded = try JSONDecoder().decode(RoastRecord.self, from: data)

        XCTAssertEqual(decoded.id, original.id)
        XCTAssertEqual(decoded.fileName, "guji.alog")
        XCTAssertEqual(decoded.title, "Guji Shakiso")
        XCTAssertEqual(decoded.roastDate, original.roastDate)
        XCTAssertEqual(decoded.importedAt, original.importedAt)
        XCTAssertTrue(decoded.durationSeconds.isNaN)
        XCTAssertEqual(decoded.beans, "Guji")
        XCTAssertEqual(decoded.unitCode, "C")
        XCTAssertEqual(decoded.sourceFileName, "profile1.alog")
    }

    func testCodableRoundTripKeepsFiniteDuration() throws {
        let original = RoastRecord(
            fileName: "a.alog",
            title: "A",
            roastDate: Date(timeIntervalSince1970: 0),
            durationSeconds: 617.5,
            beans: "",
            unitCode: "F"
        )
        let decoded = try JSONDecoder().decode(
            RoastRecord.self,
            from: JSONEncoder().encode(original)
        )
        XCTAssertEqual(decoded.durationSeconds, 617.5, accuracy: 1e-9)
        XCTAssertEqual(decoded.unitCode, "F")
    }

    func testDecodingMissingOptionalFieldsUsesDefaults() throws {
        let id = UUID()
        let json = """
        {"id":"\(id.uuidString)","fileName":"old.alog","title":"Old","roastDate":0,"importedAt":0}
        """
        let decoded = try JSONDecoder().decode(RoastRecord.self, from: Data(json.utf8))

        XCTAssertEqual(decoded.id, id)
        XCTAssertTrue(decoded.durationSeconds.isNaN)
        XCTAssertEqual(decoded.beans, "")
        XCTAssertEqual(decoded.unitCode, "C")
        XCTAssertEqual(decoded.sourceFileName, "")
    }
}
