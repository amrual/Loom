#ifndef LOOM_GLASS_H
#define LOOM_GLASS_H

#include "loom_bridge.h"

LoomBridgeAnswer loom_glass_program(const uint64_t *_Nonnull words, size_t count,
                                    const uint8_t *_Nonnull pixels, size_t length);

typedef struct { double start[2], out[2], into[2], end[2]; } LoomGlassWaveArc;
typedef struct { double width, center_x, center_y, rest, amplitude; bool disc; } LoomGlassWaveArea;
typedef struct { double low, high, opacity; } LoomGlassWaveInk;

LoomGlassWaveInk loom_glass_wave_crest(const float *_Nonnull values, size_t count, size_t index,
                                        LoomGlassWaveArea area, LoomGlassWaveArc *_Nonnull arcs, size_t length);

#endif
