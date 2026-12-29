#ifndef LOOM_GLASS_H
#define LOOM_GLASS_H

#include "loom_bridge.h"

LoomBridgeAnswer loom_glass_program(const uint64_t *_Nonnull words, size_t count,
                                    const uint8_t *_Nonnull pixels, size_t length);

uint32_t loom_glass_bounds(const uint64_t *_Nonnull words, size_t count, double *_Nonnull box, size_t length);
uint32_t loom_glass_fit(const uint64_t *_Nonnull words, size_t count, double *_Nonnull output, size_t length);
LoomBridgeAnswer loom_glass_outline(const uint64_t *_Nonnull words, size_t count, double *_Nonnull output, size_t length);
LoomBridgeAnswer loom_glass_outline_mask(uint64_t outline, size_t width, size_t height);
LoomBridgeAnswer loom_glass_ring_mask(const uint64_t *_Nonnull words, size_t count, size_t width, size_t height);

#endif
