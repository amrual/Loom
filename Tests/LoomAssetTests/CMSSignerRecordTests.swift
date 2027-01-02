import Foundation
import LoomAssetWire
import XCTest

final class CMSSignerRecordTests: XCTestCase {
    private func records() throws -> [LoomCMSSignerRecord] {
        let signature = Data((0..<256).map { UInt8(truncatingIfNeeded: $0) })
        let attributes = Data([0x31, 0x06, 0x30, 0x04, 0x05, 0x00, 0x05, 0x00])
        return [
            try XCTUnwrap(LoomCMSSignerRecord(algorithm: .rsaSHA256, signature: signature, signedAttributes: attributes)),
            try XCTUnwrap(LoomCMSSignerRecord(algorithm: .rsaSHA256, signature: signature, signedAttributes: nil)),
            try XCTUnwrap(LoomCMSSignerRecord(algorithm: .ecdsaSHA256, signature: Data(repeating: 0x55, count: 64), signedAttributes: attributes))
        ]
    }

    func testRecordsRoundTripAndRejectTrailingOrTruncatedBytes() throws {
        for record in try records() {
            XCTAssertEqual(LoomCMSSignerRecord.decode(record.encoded), record)
            let slice = (Data([1, 2]) + record.encoded).dropFirst(2)
            XCTAssertEqual(LoomCMSSignerRecord.decode(slice), record)
            XCTAssertNil(LoomCMSSignerRecord.decode(record.encoded + Data([0])))
            XCTAssertNil(LoomCMSSignerRecord.decode(record.encoded.dropLast()))
        }
    }

    func testRecordDecoderSurvivesMutations() throws {
        var seed: UInt64 = 0x9e37_79b9_7f4a_7c15
        func next() -> Int {
            seed ^= seed << 13
            seed ^= seed >> 7
            seed ^= seed << 17
            return Int(truncatingIfNeeded: seed & 0x7fff_ffff)
        }
        for record in try records() {
            let encoded = record.encoded
            for iteration in 0..<1500 {
                var bytes = [UInt8](encoded)
                switch iteration % 3 {
                case 0: bytes = Array(bytes.prefix(next() % bytes.count))
                case 1: bytes[next() % bytes.count] = UInt8(truncatingIfNeeded: next())
                default: bytes[next() % bytes.count] ^= 0x80
                }
                _ = LoomCMSSignerRecord.decode(Data(bytes))
            }
        }
    }
}
