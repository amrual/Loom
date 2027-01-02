import Foundation
import LoomAssetClient
import LoomAssetCore
import LoomAssetWire
import LoomWireBytes
import XCTest

final class AssetWireMessageTests: XCTestCase {
    private typealias Operation = LoomAssetServiceInterface.Operation
    private typealias Status = LoomAssetServiceInterface.Status

    private let manifest = ZipEntry("plugin.json", Data(#"{"format":1}"#.utf8))
    private let escapingPaths = [
        "../plugin.json", "documents/../../plugin.json", "/plugin.json", "./plugin.json",
        "documents/" + "/main.loom", "documents/", "..\\plugin.json", "documents\\main.loom",
        "C:/plugin.json", "documents/.hidden", "caf\u{e9}.json", "plugin.json\0"
    ]

    private func sliced(_ data: Data) -> Data {
        (Data([0xde, 0xad, 0xbe]) + data).dropFirst(3)
    }

    private func onWorker(_ body: @escaping () throws -> Void) {
        let finished = expectation(description: "Worker completed")
        DispatchQueue.global(qos: .userInitiated).async {
            defer { finished.fulfill() }
            do {
                try body()
            } catch {
                XCTFail("Unexpected worker error: \(error)")
            }
        }
        wait(for: [finished], timeout: 10)
    }

    func testEnvelopeGoldenHeaderAndAllOperationsRoundTripFromSlices() throws {
        let body = Data([0x7b, 0x7d])
        let request = try XCTUnwrap(LoomAssetWireMessage.encodeRequest(body, operation: .widgetState,
                                                                       requestId: 0x0102_0304_0506_0708,
                                                                       generation: 0x1112_1314_1516_1718))
        XCTAssertEqual(request.count, LoomAssetEnvelope.headerBytes + body.count)
        XCTAssertEqual(Array(request.prefix(LoomAssetEnvelope.headerBytes)), [
            0x00, 0x00, 0x00, 0x02,
            0x4c, 0x41, 0x53, 0x31,
            0x00, 0x01,
            0x01, 0x00,
            0x00, 0x00, 0x00, 0x04,
            0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08,
            0x11, 0x12, 0x13, 0x14, 0x15, 0x16, 0x17, 0x18,
            0x00, 0x00, 0x00, 0x00
        ])

        for (index, operation) in Operation.allCases.enumerated() {
            let reqId = UInt64(10 + index)
            let gen = UInt64(20 + index)
            let reqBytes = try XCTUnwrap(LoomAssetWireMessage.encodeRequest(Data([1, 2, 3]), operation: operation,
                                                                            requestId: reqId, generation: gen))
            let decodedReq = try XCTUnwrap(LoomAssetEnvelope.decode(sliced(reqBytes)))
            XCTAssertEqual(decodedReq.requestId, reqId)
            XCTAssertEqual(decodedReq.generation, gen)
            XCTAssertEqual(decodedReq.operation, operation)
            XCTAssertEqual(decodedReq.kind, .request)
            XCTAssertEqual(decodedReq.body, Data([1, 2, 3]))

            for status in [Status.malformed, .unavailable, .busy] {
                let errBytes = try XCTUnwrap(LoomAssetWireMessage.encodeFailureReply(status, operation: operation,
                                                                                     requestId: reqId, generation: gen))
                XCTAssertEqual(errBytes.count, LoomAssetEnvelope.headerBytes)
                XCTAssertEqual(LoomAssetWireMessage.decodeReply(sliced(errBytes), expectedOperation: operation,
                                                                requestId: reqId, generation: gen), .status(status))
            }
        }
    }

    func testRejectsTruncatedFramesUnknownVersionsExcessLengthsAndNonEmptyErrors() throws {
        let files = ["plugin.json": manifest.body]
        let archiveReply = try XCTUnwrap(LoomAssetWireMessage.encodeFilesReply(files, operation: .archive, requestId: 3, generation: 2))
        let valueReply = try XCTUnwrap(LoomAssetWireMessage.encodeValueReply(.record(["k": .string("v")]),
                                                                             operation: .localization, requestId: 4, generation: 2))
        for frame in [archiveReply, valueReply] {
            for prefix in 0 ..< frame.count {
                XCTAssertNil(LoomAssetEnvelope.decode(frame.prefix(prefix)))
            }
            XCTAssertNil(LoomAssetEnvelope.decode(frame + Data([0])))
        }

        let base = try XCTUnwrap(LoomAssetWireMessage.encodeRequest(Data([0x7b, 0x7d]), operation: .widgetState, requestId: 5, generation: 1))

        var badMagic = base
        badMagic[4] ^= 1
        XCTAssertNil(LoomAssetEnvelope.decode(badMagic))

        for version: [UInt8] in [[0, 0], [0, 2], [255, 255]] {
            var mutated = base
            mutated[8] = version[0]
            mutated[9] = version[1]
            XCTAssertNil(LoomAssetEnvelope.decode(mutated))
        }

        for kind: UInt8 in [0, 3, 255] {
            var mutated = base
            mutated[10] = kind
            XCTAssertNil(LoomAssetEnvelope.decode(mutated))
        }

        for status: UInt8 in [1, 2, 3, 4, 255] {
            var mutated = base
            mutated[11] = status
            XCTAssertNil(LoomAssetEnvelope.decode(mutated))
        }

        for op: [UInt8] in [[0, 0, 0, 0], [0, 0, 0, 10], [255, 255, 255, 255]] {
            var mutated = base
            for i in 0 ..< 4 { mutated[12 + i] = op[i] }
            XCTAssertNil(LoomAssetEnvelope.decode(mutated))
        }

        var zeroReqId = base
        for i in 16 ..< 24 { zeroReqId[i] = 0 }
        XCTAssertNil(LoomAssetEnvelope.decode(zeroReqId))

        var zeroGen = base
        for i in 24 ..< 32 { zeroGen[i] = 0 }
        XCTAssertNil(LoomAssetEnvelope.decode(zeroGen))

        var nonZeroReserved = base
        nonZeroReserved[35] = 1
        XCTAssertNil(LoomAssetEnvelope.decode(nonZeroReserved))

        var zeroLengthRequest = Data(base.prefix(LoomAssetEnvelope.headerBytes))
        for i in 0 ..< 4 { zeroLengthRequest[i] = 0 }
        XCTAssertNil(LoomAssetEnvelope.decode(zeroLengthRequest))

        let cap = UInt32(Operation.widgetState.maxInputBytes + 1)
        var excessHeader = Data(base.prefix(LoomAssetEnvelope.headerBytes))
        excessHeader[0] = UInt8(truncatingIfNeeded: cap >> 24)
        excessHeader[1] = UInt8(truncatingIfNeeded: cap >> 16)
        excessHeader[2] = UInt8(truncatingIfNeeded: cap >> 8)
        excessHeader[3] = UInt8(truncatingIfNeeded: cap)
        XCTAssertNil(LoomAssetEnvelope.decode(excessHeader))

        var nonEmptyError = try XCTUnwrap(LoomAssetWireMessage.encodeFailureReply(.malformed, operation: .archive, requestId: 1, generation: 1))
        nonEmptyError[3] = 1
        nonEmptyError.append(0)
        XCTAssertNil(LoomAssetEnvelope.decode(nonEmptyError))
    }

    func testHelperRefusesBadFramesBeforeReadingJSONOrPropertyLists() throws {
        for operation in [Operation.json, .installedPackage, .localization] {
            let frame = try XCTUnwrap(LoomAssetWireMessage.encodeRequest(Data("{}".utf8), operation: operation))
            for offset in [0, 4, 9, 10, 11, 12, 23, 31, 35] {
                var damaged = frame
                damaged[offset] ^= 1
                XCTAssertNil(LoomAssetProcessor.answer(sliced(damaged)), "\(operation) byte \(offset)")
            }
            XCTAssertNil(LoomAssetProcessor.answer(frame.dropLast()))
            XCTAssertNil(LoomAssetProcessor.answer(frame + Data([0])))
        }
        XCTAssertNil(LoomAssetWireMessage.encodeFailureReply(.success, operation: .json))
        XCTAssertNil(LoomAssetWireMessage.encodeValueReply(.double(.nan), operation: .json))
        XCTAssertNil(LoomAssetWireMessage.encodeValueReply(.record(["key": .int(1)]), operation: .localization))
    }

    func testArchiveReplyWritesTheSameBytesAndDecodesSlices() throws {
        let files = ["plugin.json": manifest.body, "documents/main.loom": Data("Text(\"Hello\")".utf8)]
        let payload = try LoomAssetArchivePayload.encode(files)
        let expected = try XCTUnwrap(LoomAssetEnvelope(kind: .reply, operation: .archive,
                                                       requestId: 7, generation: 3, body: payload)).encode()
        let actual = try XCTUnwrap(LoomAssetWireMessage.encodeFilesReply(files, operation: .archive,
                                                                         requestId: 7, generation: 3))
        XCTAssertEqual(actual, expected)
        XCTAssertEqual(LoomAssetWireMessage.decodeReply(sliced(actual), expectedOperation: .archive,
                                                        requestId: 7, generation: 3),
                       .success(.files(files)))

        let value = try XCTUnwrap(LoomAssetWireMessage.encodeValueReply(.record(["key": .string("value")]),
                                                                         operation: .pluginMetadata,
                                                                         requestId: 7, generation: 3))
        XCTAssertEqual(LoomAssetWireMessage.decodeReply(sliced(value), expectedOperation: .pluginMetadata,
                                                        requestId: 7, generation: 3),
                       .success(.value(.record(["key": .string("value")]))))

        var invalid = files
        invalid["../outside"] = Data([1])
        XCTAssertNil(LoomAssetWireMessage.encodeFilesReply(invalid, operation: .archive,
                                                           requestId: 7, generation: 3))
    }

    func testMinimalPluginAndWidgetStateRoundTripThroughClientAndProcessorOverWire() throws {
        let client = LoomAssetClient.wire { ScriptedWireTransport(responder: LoomAssetProcessor.answer) }
        let document = Data(#"Text("Hello")"#.utf8)
        let expectedFiles = ["plugin.json": manifest.body, "documents/main.loom": document]
        let archive = zip([manifest, ZipEntry("documents/main.loom", document)])
        let installed = try PropertyListSerialization.data(fromPropertyList: ["files": expectedFiles], format: .binary, options: 0)
        let widgetJSON = Data(#"{"count":2,"open":true,"rows":["a",null]}"#.utf8)
        let localizationPlist = try PropertyListSerialization.data(fromPropertyList: ["greeting": "Hello"], format: .xml, options: 0)
        let legacyBlob = Data("LST1".utf8) + Data([1, 1, 97, 2])
        let legacyRegistry = Data([6, 1, 5, 2, 105, 100])

        onWorker {
            XCTAssertEqual(try client.files(archive, operation: .archive), expectedFiles)
            XCTAssertEqual(try client.files(installed, operation: .installedPackage), expectedFiles)
            let metadata = try client.value(self.manifest.body, operation: .pluginMetadata)
            XCTAssertEqual(metadata, .record(["format": .int(1)]))
            XCTAssertEqual(LoomAssetValue(metadata.loomValue, limits: .pluginMetadata), metadata)
            XCTAssertEqual(try client.value(widgetJSON, operation: .widgetState),
                           .record(["count": .int(2), "open": .bool(true), "rows": .list([.string("a"), .null])]))
            XCTAssertEqual(try client.value(Data("[1,2]".utf8), operation: .json), .list([.int(1), .int(2)]))
            XCTAssertEqual(try client.value(Data(#"{"event":"tap"}"#.utf8), operation: .widgetCallback), .record(["event": .string("tap")]))
            XCTAssertEqual(try client.value(localizationPlist, operation: .localization), .record(["greeting": .string("Hello")]))
            XCTAssertEqual(try client.value(legacyBlob, operation: .storeBlob), .record(["a": .bool(true)]))
            XCTAssertEqual(try client.value(legacyRegistry, operation: .storeRegistry), .list([.string("id")]))
        }
    }

    func testClientAndProcessorRejectMalformedInputsPathsExpansionAndForgedPayloadsWithNoPartialPackage() throws {
        let client = LoomAssetClient.wire { ScriptedWireTransport(responder: LoomAssetProcessor.answer) }

        onWorker {
            let malformedJSONInputs = [
                Data(#"{"a":"#.utf8), Data(#"{"a":1}x"#.utf8), Data(#"{"a" 1}"#.utf8), Data([0x7b, 0xff, 0x7d])
            ]
            for operation in [Operation.json, .widgetState, .pluginMetadata, .widgetCallback] {
                for bad in malformedJSONInputs {
                    XCTAssertThrowsError(try client.value(bad, operation: operation)) {
                        XCTAssertEqual($0 as? LoomAssetClient.Failure, .malformed)
                    }
                }
            }
            XCTAssertThrowsError(try client.value(Data("[1]".utf8), operation: .widgetState)) {
                XCTAssertEqual($0 as? LoomAssetClient.Failure, .malformed)
            }
            XCTAssertThrowsError(try client.value(Data(#"{"a":1,"a":2}"#.utf8), operation: .pluginMetadata)) {
                XCTAssertEqual($0 as? LoomAssetClient.Failure, .malformed)
            }

            for path in self.escapingPaths {
                let badZip = zip([self.manifest, ZipEntry(path, Data([1]))])
                XCTAssertThrowsError(try client.files(badZip, operation: .archive), path) {
                    XCTAssertEqual($0 as? LoomAssetClient.Failure, .malformed)
                }
                let badInstalled = try PropertyListSerialization.data(fromPropertyList: ["files": ["plugin.json": self.manifest.body, path: Data([1])]], format: .binary, options: 0)
                XCTAssertThrowsError(try client.files(badInstalled, operation: .installedPackage), path) {
                    XCTAssertEqual($0 as? LoomAssetClient.Failure, .malformed)
                }
            }

            for duplicateZip in [
                zip([self.manifest, self.manifest]),
                zip([self.manifest, ZipEntry("Plugin.json", Data([1]))])
            ] {
                XCTAssertThrowsError(try client.files(duplicateZip, operation: .archive)) {
                    XCTAssertEqual($0 as? LoomAssetClient.Failure, .malformed)
                }
            }

            var symlink = ZipEntry("assets/link", Data("../../outside".utf8))
            symlink.mode = 0xa1ff
            XCTAssertThrowsError(try client.files(zip([self.manifest, symlink]), operation: .archive)) {
                XCTAssertEqual($0 as? LoomAssetClient.Failure, .malformed)
            }

            let nineMiB = ZipEntry.zeros("assets/a.bin", repeats: 36_577)
            var secondNineMiB = nineMiB
            secondNineMiB.name = "assets/b.bin"
            var understated = nineMiB
            understated.size = 1024
            for excessive in [
                zip([self.manifest, nineMiB, secondNineMiB]),
                zip([self.manifest, understated]),
                zip([self.manifest, ZipEntry("documents/main.loom", Data(count: (128 << 10) + 1))]),
                zip([self.manifest, ZipEntry("signature.json", Data(count: (32 << 10) + 1))]),
                zip((0 ..< 129).map { ZipEntry("assets/\($0)", Data()) })
            ] {
                XCTAssertThrowsError(try client.files(excessive, operation: .archive)) {
                    XCTAssertEqual($0 as? LoomAssetClient.Failure, .malformed)
                }
            }

            XCTAssertEqual(try client.files(zip([self.manifest]), operation: .archive),
                           ["plugin.json": self.manifest.body])
        }

        var forgedEscaping = Data()
        LoomWireBytes.append(UInt32(0x3141_4d4c), to: &forgedEscaping)
        LoomWireBytes.append(UInt32(1), to: &forgedEscaping)
        let badName = Data("../outside".utf8)
        LoomWireBytes.append(UInt16(badName.count), to: &forgedEscaping)
        LoomWireBytes.append(UInt32(1), to: &forgedEscaping)
        forgedEscaping.append(badName)
        forgedEscaping.append(0x41)
        let forgedEnvelope = try XCTUnwrap(LoomAssetEnvelope(kind: .reply, status: .success, operation: .archive,
                                                             requestId: 1, generation: 1, body: forgedEscaping))
        XCTAssertNil(LoomAssetWireMessage.decodeReply(forgedEnvelope.encode(), expectedOperation: .archive, requestId: 1, generation: 1))

        let listValueBytes = try LoomAssetValuePayload.encode(.list([.int(1)]), limits: .widgetState)
        let forgedWidgetReply = try XCTUnwrap(LoomAssetEnvelope(kind: .reply, status: .success, operation: .widgetState,
                                                                requestId: 1, generation: 1, body: listValueBytes))
        XCTAssertNil(LoomAssetWireMessage.decodeReply(forgedWidgetReply.encode(), expectedOperation: .widgetState, requestId: 1, generation: 1))

        let nonStringL10n = try LoomAssetValuePayload.encode(.record(["k": .int(1)]), limits: .storeRegistry)
        let forgedL10nReply = try XCTUnwrap(LoomAssetEnvelope(kind: .reply, status: .success, operation: .localization,
                                                              requestId: 1, generation: 1, body: nonStringL10n))
        XCTAssertNil(LoomAssetWireMessage.decodeReply(forgedL10nReply.encode(), expectedOperation: .localization, requestId: 1, generation: 1))
    }

    func testAnAnswerIsTheReplyToItsRequest() throws {
        let document = Data("Text(\"Hello\")".utf8)
        let archive = zip([manifest, ZipEntry("documents/main.loom", document)])
        let files = LoomAssetWireMessage.encodeFilesReply(["plugin.json": manifest.body, "documents/main.loom": document],
                                                          operation: .archive, requestId: 7, generation: 3)
        let value = LoomAssetWireMessage.encodeValueReply(.record([:]), operation: .widgetState, requestId: 7, generation: 3)
        let requests: [(Data, Operation, Data?)] = [(archive, .archive, files), (archive.dropLast(), .archive, nil), (Data("{}".utf8), .widgetState, value),
                                                    (Data("[1]".utf8), .widgetState, nil), (Data("{".utf8), .json, nil), (Data("LST1".utf8), .storeBlob, nil)]
        for (input, operation, reply) in requests {
            let frame = try XCTUnwrap(LoomAssetWireMessage.encodeRequest(input, operation: operation, requestId: 7, generation: 3))
            let failure = LoomAssetWireMessage.encodeFailureReply(.malformed, operation: operation, requestId: 7, generation: 3)
            XCTAssertEqual(LoomAssetProcessor.answer(frame), try XCTUnwrap(reply ?? failure))
            XCTAssertNil(LoomAssetProcessor.answer(frame.dropLast()))
        }
        XCTAssertNil(LoomAssetProcessor.answer(Data()))
    }

    func testPendingReplyBudgetRefusesTheFourthArchive() {
        let input = zip([manifest])
        let started = DispatchSemaphore(value: 0), gate = DispatchSemaphore(value: 0)
        let client = LoomAssetClient.wire {
            ScriptedWireTransport { frame in
                started.signal()
                gate.wait()
                return LoomAssetProcessor.answer(frame)
            }
        }
        let finished = expectation(description: "The admitted archives finish")
        finished.expectedFulfillmentCount = 3
        for _ in 0 ..< 3 {
            Thread.detachNewThread {
                XCTAssertEqual(try? client.files(input, operation: .archive), ["plugin.json": self.manifest.body])
                finished.fulfill()
            }
            started.wait()
        }
        onWorker {
            XCTAssertThrowsError(try client.files(input, operation: .archive)) {
                XCTAssertEqual($0 as? LoomAssetClient.Failure, .busy)
            }
        }
        for _ in 0 ..< 3 { gate.signal() }
        wait(for: [finished], timeout: 10)
    }

    func testTheClientReadsEveryValueReplyUpToTheLimits() throws {
        let strings = try PropertyListSerialization.data(fromPropertyList: ["Save": "Speichern", "é": "🐈"], format: .xml, options: 0)
        var requests: [(Data, Operation)] = [(Data("LST1\u{1}\u{1}a\u{6}\u{1}\u{0}".utf8), .storeBlob), (Data([6, 2, 0, 5, 1, 97]), .storeRegistry), (strings, .localization)]
        for operation in [Operation.json, .widgetState, .pluginMetadata, .widgetCallback] {
            let limits = try XCTUnwrap(operation.valueLimits)
            let deep = String(repeating: "[", count: limits.depth - 1) + "1" + String(repeating: "]", count: limits.depth - 1)
            let wide = [String](repeating: "0", count: limits.nodes - 2).joined(separator: ",")
            requests += [(Data("{\"é\":\(deep),\"n\":[null,true,0.5,\"🐈\",{}]}".utf8), operation), (Data("{\"n\":[\(wide)]}".utf8), operation)]
        }
        for (input, operation) in requests {
            let limits = try XCTUnwrap(operation.valueLimits)
            let frame = try XCTUnwrap(LoomAssetWireMessage.encodeRequest(input, operation: operation, requestId: 7, generation: 3))
            let answer = try XCTUnwrap(LoomAssetProcessor.answer(frame))
            guard case let .success(.value(value))? = LoomAssetWireMessage.decodeReply(answer, expectedOperation: operation, requestId: 7, generation: 3) else {
                XCTFail("The client refused the reply to \(operation)")
                continue
            }
            let payload = try LoomAssetValuePayload.encode(value, limits: limits)
            XCTAssertEqual(answer, LoomAssetEnvelope(kind: .reply, operation: operation, requestId: 7, generation: 3, body: payload)?.encode())
            XCTAssertEqual(answer, LoomAssetWireMessage.encodeValueReply(value, operation: operation, requestId: 7, generation: 3))
        }
    }

    func testATransportThatRecoversItselfServesTheNextRequestAtOnce() {
        for recovers in [true, false] {
            var requests = 0
            let transport = ScriptedWireTransport(recoversItself: recovers) { frame in
                requests += 1
                return requests == 1 ? nil : LoomAssetProcessor.answer(frame)
            }
            let client = LoomAssetClient.wire { transport }
            onWorker {
                XCTAssertThrowsError(try client.value(Data("[1]".utf8), operation: .json)) {
                    XCTAssertEqual($0 as? LoomAssetClient.Failure, .unavailable)
                }
                XCTAssertEqual(try? client.value(Data("[1]".utf8), operation: .json), recovers ? .list([.int(1)]) : nil)
            }
            XCTAssertEqual(transport.invalidations, recovers ? 0 : 1)
        }
    }

    func testArchiveNamesWithAByteOrderMarkAreRejected() throws {
        XCTAssertThrowsError(try LoomAssetArchiveParser.files(zip([ZipEntry("\u{feff}plugin.json", manifest.body)])))
        let name = "\u{feff}plugin.json"
        var reply = Data()
        LoomWireBytes.append(UInt32(0x3141_4d4c), to: &reply)
        LoomWireBytes.append(UInt32(1), to: &reply)
        LoomWireBytes.append(UInt16(name.utf8.count), to: &reply)
        LoomWireBytes.append(UInt32(1), to: &reply)
        reply.append(contentsOf: name.utf8)
        reply.append(0)
        XCTAssertThrowsError(try LoomAssetArchivePayload.decode(reply))
    }

    func testAnInstalledClientBecomesTheSharedOne() {
        let original = LoomAssetClient.shared, client = LoomAssetClient.wire { nil }
        defer { LoomAssetClient.install(original) }
        LoomAssetClient.install(client)
        XCTAssertTrue(LoomAssetClient.shared === client)
    }

    func testClientRejectsRepliesTaggedForTheWrongOperationAndFailsClosed() throws {
        let validArchive = zip([manifest])
        let validFiles = ["plugin.json": manifest.body]

        let wrongTagPairs: [(requested: Operation, replied: Operation, input: Data, body: Data)] = [
            (.archive, .installedPackage, validArchive, try LoomAssetArchivePayload.encode(validFiles)),
            (.installedPackage, .archive, validArchive, try LoomAssetArchivePayload.encode(validFiles)),
            (.widgetState, .json, Data("{}".utf8), try LoomAssetValuePayload.encode(.record([:]), limits: .json)),
            (.json, .pluginMetadata, Data("{}".utf8), try LoomAssetValuePayload.encode(.record([:]), limits: .pluginMetadata)),
            (.archive, .json, validArchive, try LoomAssetValuePayload.encode(.record([:]), limits: .json)),
            (.json, .archive, Data("{}".utf8), try LoomAssetArchivePayload.encode(validFiles))
        ]

        for pair in wrongTagPairs {
            let transport = ScriptedWireTransport { frame in
                guard let req = LoomAssetEnvelope.decode(frame), req.kind == .request else { return nil }
                return LoomAssetEnvelope(kind: .reply, status: .success, operation: pair.replied,
                                         requestId: req.requestId, generation: req.generation, body: pair.body)?.encode()
            }
            let client = LoomAssetClient.wire { transport }
            onWorker {
                if pair.requested.valueLimits == nil {
                    XCTAssertThrowsError(try client.files(pair.input, operation: pair.requested)) {
                        XCTAssertEqual($0 as? LoomAssetClient.Failure, .invalidReply)
                    }
                } else {
                    XCTAssertThrowsError(try client.value(pair.input, operation: pair.requested)) {
                        XCTAssertEqual($0 as? LoomAssetClient.Failure, .invalidReply)
                    }
                }
            }
            XCTAssertEqual(transport.invalidations, 1)
        }

        let wrongErrorTag = ScriptedWireTransport { frame in
            guard let req = LoomAssetEnvelope.decode(frame), req.kind == .request else { return nil }
            return LoomAssetWireMessage.encodeFailureReply(.malformed, operation: .json,
                                                           requestId: req.requestId, generation: req.generation)
        }
        let errorClient = LoomAssetClient.wire { wrongErrorTag }
        onWorker {
            XCTAssertThrowsError(try errorClient.value(Data("{}".utf8), operation: .widgetState)) {
                XCTAssertEqual($0 as? LoomAssetClient.Failure, .invalidReply)
            }
        }
        XCTAssertEqual(wrongErrorTag.invalidations, 1)

        for mismatch in ["id", "generation"] {
            let transport = ScriptedWireTransport { frame in
                guard let req = LoomAssetEnvelope.decode(frame), req.kind == .request else { return nil }
                let reqId = mismatch == "id" ? req.requestId + 1 : req.requestId
                let gen = mismatch == "generation" ? req.generation + 1 : req.generation
                return LoomAssetWireMessage.encodeValueReply(.record([:]), operation: req.operation,
                                                             requestId: reqId, generation: gen)
            }
            let client = LoomAssetClient.wire { transport }
            onWorker {
                XCTAssertThrowsError(try client.value(Data("{}".utf8), operation: .widgetState)) {
                    XCTAssertEqual($0 as? LoomAssetClient.Failure, .invalidReply)
                }
            }
            XCTAssertEqual(transport.invalidations, 1)
        }

        let missingClient = LoomAssetClient.wire { nil }
        XCTAssertThrowsError(try missingClient.value(Data("{}".utf8), operation: .json)) {
            XCTAssertEqual($0 as? LoomAssetClient.Failure, .unavailable)
        }
        onWorker {
            XCTAssertThrowsError(try missingClient.value(Data("{}".utf8), operation: .json)) {
                XCTAssertEqual($0 as? LoomAssetClient.Failure, .unavailable)
            }
            XCTAssertThrowsError(try missingClient.value(Data(), operation: .json)) {
                XCTAssertEqual($0 as? LoomAssetClient.Failure, .malformed)
            }
            XCTAssertThrowsError(try missingClient.value(Data(count: Operation.json.maxInputBytes + 1), operation: .json)) {
                XCTAssertEqual($0 as? LoomAssetClient.Failure, .malformed)
            }
        }
    }
}

private final class ScriptedWireTransport: LoomAssetWireTransport {
    let recoversItself: Bool
    private let lock = NSLock()
    private(set) var invalidations = 0
    private let responder: (Data) -> Data?

    init(recoversItself: Bool = false, responder: @escaping (Data) -> Data?) {
        self.recoversItself = recoversItself
        self.responder = responder
    }

    func start(onDisconnect: @escaping () -> Void) {}

    func send(_ request: Data, completion: @escaping (Data?) -> Void) {
        completion(responder(request))
    }

    func invalidate() {
        lock.lock()
        invalidations += 1
        lock.unlock()
    }
}
