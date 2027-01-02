#ifndef LOOM_VECTORS_H
#define LOOM_VECTORS_H

#include "loom_bridge.h"

typedef struct { double x, y, width, height; } LoomVectorRect;
typedef struct { size_t length; bool whole; } LoomPathSize;
enum { LOOM_PATH_VERBS, LOOM_PATH_CUBICS, LOOM_PATH_MASK };
typedef struct { uint32_t kind; double x, y, width, height, box_width, box_height; } LoomPathTarget;
LoomPathSize loom_path_data(const char *_Nonnull text, size_t length, LoomPathTarget target, double *_Nonnull output, size_t capacity);


typedef struct { int64_t line, location; double x, advance, line_start; } LoomVectorPen;
typedef struct { int64_t line, location; LoomVectorRect frame; double origin[2]; } LoomVectorGlyph;
typedef struct { int64_t lines; double height, origin[2]; bool is_centered; } LoomVectorTextBox;
typedef struct { size_t glyph, copy; double center[2], anchor[2], distance; } LoomVectorLayout;
typedef struct { LoomVectorRect rect; double radius, offset, speed, inset; int64_t copies; } LoomVectorTextPath;
typedef struct { double distance; int64_t copy; } LoomVectorCluster;
typedef struct { LoomBridgeAnswer samples; size_t frames, layouts; double carried, duration; uint32_t state; } LoomVectorPlan;

LoomVectorPlan loom_vector_plan(LoomVectorTextPath path, bool animate, double carried, LoomVectorTextBox box,
    const LoomVectorPen *_Nonnull pens, size_t pen_count, const LoomVectorGlyph *_Nonnull glyphs, size_t count, double tracking,
    const LoomVectorCluster *_Nonnull retained, size_t retained_count, LoomVectorLayout *_Nonnull output, size_t length);

typedef struct { double x, y; } LoomVectorPoint;

LoomBridgeAnswer loom_vector_table_open(const uint8_t *_Nonnull bytes, size_t length);

typedef struct { size_t max_nodes, max_points, max_stops, max_depth, max_gradients, max_clips, max_dash, max_source_bytes, max_use_depth; } LoomVectorLimits;
typedef struct { LoomBridgeAnswer refusal; size_t position; uint64_t digest; double scale[2], origin[2]; float width, height; uint32_t solid_color, state; } LoomVectorRead;

LoomVectorRead loom_vector_open(const uint8_t *_Nonnull bytes, size_t length, size_t start, LoomVectorLimits limits, bool is_checked);

#endif
