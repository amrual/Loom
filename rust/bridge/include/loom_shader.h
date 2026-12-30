#ifndef LOOM_SHADER_H
#define LOOM_SHADER_H

#include "loom_bridge.h"

typedef struct { size_t columns, rows; double block; } LoomShaderGrid;
LoomShaderGrid loom_shader_scatter(double width, double height, double block, float requested, bool trusted);

typedef struct {
    double x, y, width, height, advance, ascent, descent;
    size_t has_ink;
} LoomGlyphMeasure;
typedef struct {
    size_t source, x, y;
    double rect[4];
    float uv[4], size[2], offset[2];
} LoomGlyphCell;
typedef struct {
    size_t count, columns, cell_width, cell_height, width, height;
    double scale;
} LoomGlyphGrid;
LoomGlyphGrid loom_shader_glyph_plan(const LoomGlyphMeasure *_Nonnull input, size_t count, bool outlines,
                                    double scale, LoomGlyphCell *_Nonnull output, size_t capacity);

typedef struct { float scale[2], radius[2], within[4]; uint32_t flags; } LoomShaderChainPass;
typedef struct {
    double scale, content_scale;
    size_t width, height, index, kind;
    float sigma, within[4];
    uint32_t flags;
} LoomShaderChainDraw;
#define LOOM_SHADER_CHAIN_SHADER 1u
#define LOOM_SHADER_CHAIN_EXTENDS 2u
#define LOOM_SHADER_CHAIN_LINEAR 4u
#define LOOM_SHADER_CHAIN_WITHIN 8u
#define LOOM_SHADER_CHAIN_INTO_TARGET 16u
#define LOOM_SHADER_CHAIN_VERTICAL 32u
#define LOOM_SHADER_CHAIN_COPY 1u
#define LOOM_SHADER_CHAIN_BLUR 2u
#define LOOM_SHADER_CHAIN_UNIFORM 140u
size_t loom_shader_chain_plan(const LoomShaderChainPass *_Nonnull input, size_t count, size_t width, size_t height,
                              double size_width, double size_height, double scale,
                              LoomShaderChainDraw *_Nonnull output, size_t capacity,
                              float *_Nonnull uniforms, size_t floats);

LoomBridgeAnswer loom_shader_program(const uint64_t *_Nonnull words, size_t count,
                                     const uint8_t *_Nullable name, size_t length);
LoomBridgeAnswer loom_shader_source(uint64_t build, const uint8_t *_Nonnull input, size_t count);
LoomBridgeAnswer loom_shader_diagnostic(uint64_t file_length, const uint8_t *_Nonnull input, size_t count);
LoomBridgeAnswer loom_shader_words(uint64_t program);

#endif
