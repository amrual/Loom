#ifndef LOOM_FRAME_CLOCK_H
#define LOOM_FRAME_CLOCK_H

#include "loom_scroll.h"
#include "loom_vectors.h"

typedef struct {
    int64_t divisor, transitions;
    uint8_t reason;
    double recovery_delay, level, trend, peak;
    uint64_t late, missed, overrun, overdue, hot;
    int64_t observed, projected_run;
    double last, changed_at;
    uint8_t stepped_up;
    double warm_since, recovery_since;
    int64_t recovery_count, recovery_warm, probe;
} LoomPacer;

bool loom_pacer_step(LoomPacer *_Nonnull state, double timestamp, double period, double end, double work, double native_period, bool resume);

typedef struct { float minimum, maximum, preferred; bool valid; } LoomRateChoice;
typedef struct { LoomRateChoice choice; double timer; int64_t divisor; float nativeRate; bool pace; double shared; } LoomClockSchedule;
LoomClockSchedule loom_clock_schedule(float screen, float cap, float threshold, bool automatic, double rate, bool capped, int64_t divisor, bool fast, const double *_Nonnull intervals, size_t count, bool low_power, bool scroll);
typedef struct { intptr_t rate; double refresh, period, beat, target, stepped; } LoomClockWindow;
typedef struct { float minimum, maximum, preferred; double made, last, target, timestamp; bool due, changed; } LoomClockLink;
typedef struct { double wait, grace, patience; bool changed; } LoomClockFrame;
LoomClockFrame loom_clock_window(LoomClockWindow *_Nonnull state, LoomClockLink *_Nonnull links, size_t count, double time, double refresh, bool drawn);

double loom_clock_bezier(double a, double b, double c, double d, double progress);

typedef struct { double width, height; } LoomModalSize;
typedef struct { double x, y; } LoomModalPoint;
typedef struct {
    double radius, controlRadius, border, alpha, shadow;
    uint8_t corners;
    bool hasControl;
} LoomModalStyle;
typedef struct { double bottomLeft, bottomRight, topRight, topLeft; } LoomModalCorners;
typedef struct {
    double fraction;
    LoomControlRect box;
    double radius;
    LoomModalCorners radii;
    double shadowOpacity, borderWidth, backgroundOpacity, dimOpacity;
    LoomModalSize control;
    double controlOpacity;
    LoomModalPoint position;
    LoomModalSize content;
    double contentScale, contentOpacity;
    LoomModalPoint offset;
    bool landed, valid;
} LoomModalFrame;
typedef struct { bool restore, show, remove, outdated; } LoomModalEnding;
typedef struct { LoomModalFrame frame; LoomModalEnding finish; bool completed; } LoomModalTick;
typedef struct { double duration; size_t count; uint64_t generation; } LoomModalTrack;
typedef struct { LoomControlRect frame, viewport; LoomModalPoint origin, unit; bool live; } LoomModalLanding;
typedef struct { LoomBridgeAnswer answer; LoomModalTrack track; } LoomModalStart;

LoomModalStart loom_modal_player(LoomModalStyle style, LoomControlRect control, LoomControlRect modal, bool opening, LoomControlRect start, bool starting, LoomModalSize size, LoomModalPoint anchor, LoomModalLanding landing, bool reduced, bool keyframes, double scale, LoomModalFrame *_Nonnull frames, size_t capacity);
LoomModalTrack loom_modal_redirect(uint64_t id, LoomControlRect modal, LoomModalSize size, double now, double scale, double shadow, LoomModalFrame *_Nonnull frames, size_t capacity);
LoomModalTick loom_modal_advance(uint64_t id, double now, double shadow);
LoomModalEnding loom_modal_end(uint64_t id, uint64_t generation, bool cancelled);

#endif
