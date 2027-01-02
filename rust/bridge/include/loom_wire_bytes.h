#ifndef LOOM_WIRE_BYTES_H
#define LOOM_WIRE_BYTES_H

#include "loom_bridge.h"

uint32_t loom_wire_sha256_digest(const uint8_t *_Nonnull bytes, size_t count, uint8_t *_Nonnull output, size_t length);

#define LOOM_WIRE_BYTES_ROOM 312

#define LOOM_WIRE_BYTES_DEFLATE 0u
#define LOOM_WIRE_BYTES_ZLIB 1u
#define LOOM_WIRE_BYTES_ZSTANDARD 2u
#define LOOM_WIRE_BYTES_BASE64 3u
#define LOOM_WIRE_BYTES_BASE64_WITH_PADDING_COUNT 4u

uint32_t loom_wire_bytes_unpack_into(uint32_t kind, const uint8_t *_Nonnull input, size_t count, uint8_t *_Nonnull output, size_t length);
LoomBridgeAnswer loom_wire_bytes_json(const uint8_t *_Nonnull bytes, size_t count, size_t nodes, size_t depth, bool unique_keys, bool is_strict);

#endif
