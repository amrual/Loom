#ifndef LOOM_SCROLL_H
#define LOOM_SCROLL_H
#include "loom_bridge.h"

typedef struct {
    int64_t selected, count;
    double offset, width;
    bool disabled, rtl, sections, hasVelocity;
    double velocity;
} LoomPagingFrame;
typedef struct { LoomBridgeAnswer state; double delta; int64_t target; uint8_t kind; bool consumed, active; } LoomPagingStep;
LoomPagingStep loom_paging_handle(uint64_t id, bool copy, uint64_t phase, uint64_t momentum, double dx, double dy, double time, bool inverted, uint8_t answer, LoomPagingFrame frame);

typedef struct { double start, track, visible, content; } LoomScrollBar;

typedef struct { double x, y, width, height; } LoomControlRect;

typedef struct { double offset, recovery; bool handled, stop; } LoomEditorScroll;
typedef enum __attribute__((enum_extensibility(open))) {
    LoomEditorScrollActionWheel, LoomEditorScrollActionScroll, LoomEditorScrollActionResize, LoomEditorScrollActionReveal,
    LoomEditorScrollActionDrag, LoomEditorScrollActionTick, LoomEditorScrollActionStop, LoomEditorScrollActionReset
} LoomEditorScrollAction;
typedef struct {
    LoomEditorScrollAction action;
    double content, height, value, bottom, unit;
    uint64_t phase, momentum;
    double time, duration;
} LoomEditorViewport;
LoomEditorScroll loom_editor_wheel(uint64_t id, LoomEditorViewport event);
typedef struct { double time, x, y, scale, opacity; } LoomPathFrame;
typedef struct { size_t count; bool scales, fades; } LoomPathRun;
LoomPathRun loom_path_run(const double *_Nonnull stops, size_t length, double base, const double *_Nonnull times, const double *_Nonnull offsets, size_t count, double origin, LoomPathFrame *_Nonnull out, size_t capacity);
#endif
