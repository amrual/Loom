#ifndef LOOM_STEP_SLIDER_H
#define LOOM_STEP_SLIDER_H
#include "loom_scroll.h"
#include "loom_vectors.h"

typedef struct { double width, height; intptr_t count; double minX, lineWidth, per, leading, trailing, top, shift, start, end; } LoomStepTrack;
typedef struct { double leading, trailing, top, bottom; } LoomStepEdges;

LoomStepTrack loom_step_track(LoomVectorPoint size, intptr_t count, LoomStepEdges edges, bool titled, const double *_Nullable markers, size_t length, double scale);
intptr_t loom_step_index(double value, intptr_t count);
LoomControlRect loom_step_rect(LoomStepTrack track, intptr_t index);
#endif
