#pragma once

#include "loom_bridge.h"

LoomBridgeAnswer loom_gltf_read(const uint8_t *_Nullable model, size_t length, const uint64_t *_Nullable numbers, size_t count);
LoomBridgeAnswer loom_model_summary(const uint8_t *_Nonnull payload, size_t length, const uint64_t *_Nonnull numbers, size_t count);
