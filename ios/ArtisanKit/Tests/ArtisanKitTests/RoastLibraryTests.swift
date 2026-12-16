import XCTest
import ArtisanCore
import ArtisanLibrary

final class RoastLibraryTests: XCTestCase {

    @MainActor
    func testImportLoadsRecordAndProfile() throws {
        let dir = try makeTemporaryDirectory(self)
        let library = RoastLibrary(directory: dir)
        try library.load()

        let data = try Fixture.data("profile1", "alog")
        let record = try library.importData(data, fileName: "profile1.alog")

        XCTAssertEqual(library.records.count, 1)
        XCTAssertEqual(record.title, "Guji Shakiso")
        XCTAssertEqual(record.sourceFileName, "profile1.alog")

        let profile = try library.profile(for: record)
        XCTAssertEqual(profile.title(), "Guji Shakiso")
        XCTAssertGreaterThan(profile.summary().sampleCount, 0)
    }

    @MainActor
    func testRenamePersistsAcrossReload() throws {
        let dir = try makeTemporaryDirectory(self)
        let library = RoastLibrary(directory: dir)
        try library.load()
        let record = try library.importData(
            try Fixture.data("profile1", "json"),
            fileName: "profile1.json"
        )

        try library.rename(record, to: "Renamed roast")

        let reopened = RoastLibrary(directory: dir)
        try reopened.load()
        let stored = try XCTUnwrap(reopened.records.first)
        XCTAssertEqual(stored.title, "Renamed roast")
        XCTAssertEqual(try reopened.profile(for: stored).title(), "Renamed roast")
    }

    @MainActor
    func testExportFileHasRequestedExtension() throws {
        let dir = try makeTemporaryDirectory(self)
        let library = RoastLibrary(directory: dir)
        try library.load()
        let record = try library.importData(
            try Fixture.data("profile1", "alog"),
            fileName: "profile1.alog"
        )

        for format in FileFormat.allCases {
            let url = try library.exportFile(for: record, format: format)
            XCTAssertEqual(url.pathExtension, format.fileExtension)
            XCTAssertTrue(FileManager.default.fileExists(atPath: url.path))
            let size = try FileManager.default
                .attributesOfItem(atPath: url.path)[.size] as? Int ?? 0
            XCTAssertGreaterThan(size, 0)
        }
    }

    @MainActor
    func testDeleteRemovesFileAndRecord() throws {
        let dir = try makeTemporaryDirectory(self)
        let library = RoastLibrary(directory: dir)
        try library.load()
        let record = try library.importData(
            try Fixture.data("profile1", "csv"),
            fileName: "profile1.csv"
        )
        let file = dir.appending(path: record.fileName)
        XCTAssertTrue(FileManager.default.fileExists(atPath: file.path))

        try library.delete([record])

        XCTAssertTrue(library.records.isEmpty)
        XCTAssertFalse(FileManager.default.fileExists(atPath: file.path))

        let reopened = RoastLibrary(directory: dir)
        try reopened.load()
        XCTAssertTrue(reopened.records.isEmpty)
    }

    @MainActor
    func testImportingGarbageThrows() throws {
        let dir = try makeTemporaryDirectory(self)
        let library = RoastLibrary(directory: dir)
        try library.load()

        XCTAssertThrowsError(
            try library.importData(Data([0x00, 0xFF, 0x42, 0x13]), fileName: "garbage.alog")
        )
        XCTAssertTrue(library.records.isEmpty)
    }
}
