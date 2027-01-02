#ifndef LOOM_CLOCK_H
#define LOOM_CLOCK_H

#include "loom_bridge.h"
#include "loom_frame_clock.h"

typedef struct {
    double duration, delay, a, b, c, d;
    uint32_t kind;
} LoomParsedCurve;

typedef struct { size_t colors, pictures; bool is_shape, is_gradient, is_contents, mixes_color; } LoomLayerSurface;
typedef struct {
    LoomControlRect previous, target, start, clipFrom, clipTo;
    double offset, tolerance, down, held, follow, distance;
    intptr_t entry;
    bool slides, resizes, hosted, fadeIn, fadeOut, wasClipping, clips, inner, viewport, visible;
    bool moves, fades, holdsParts, unclip, reshapes, allowsClip;
} LoomRowTrack;
typedef struct {
    LoomControlRect before, after;
    double opacity, innerStart, innerEnd, dx, dy;
    bool native, grows, hostView;
    uint8_t path;
    bool resize, cancelPosition;
    uint8_t fade;
} LoomRowPart;
static const uint8_t LoomRowSlide = 1, LoomRowDrawn = 2, LoomRowNative = 3, LoomRowEnter = 4;
typedef struct {
    size_t depth;
    uint64_t generation;
    double original, raised, margin;
    bool restores, capture, finish, animate, clear, ghost;
} LoomRowBatch;
typedef struct {
    double keep, height;
    uint64_t token;
    uint8_t kind;
    bool motion, fading, rescaling, present, fadeOut;
} LoomRowEvent;
static const uint8_t LoomBeginRows = 1, LoomRaiseMargin = 2, LoomEndRows = 3, LoomRestoreMargin = 4, LoomFadeGhost = 5;
typedef struct {
    double top, bottom, duration, first, start, end, last;
    bool changes, moves;
} LoomGradientTrack;
typedef struct {
    LoomControlRect launch, snapshot;
    double radius, now, until, next, duration;
    bool usesOverlay, animating, releaseOverlay, hasSnapshot, mask, covered, drawn, sample, fade, sampled, polling, drop;
} LoomFlightTrack;
typedef struct {
    LoomControlRect frame, bounds, local, smooth;
    double corners[4], radius, singleRadius, pathY, scaleY, layerRadius;
    size_t count;
    bool flipsY, overflows, unlimited, continuous, adds, matches, rounded, drawn, finish;
} LoomHostedClip;
typedef struct {
    double model[16], width, height, anchorX, anchorY, pivotX, pivotY, opacity;
    bool flipped, pivot, leaves;
} LoomLayerPose;
typedef struct {
    double model[16], anchorX, anchorY, height, frame, mediaNow, wallNow, begin, media;
    size_t width;
    uint8_t kind;
    bool flipped, flips;
} LoomSlotPlayback;
LoomBridgeAnswer loom_layer_tracks(const uint8_t *_Nullable record, size_t count, LoomLayerSurface surface, uint8_t *_Nullable out, size_t capacity,
                                   LoomRowTrack *_Nullable row, const intptr_t *_Nullable entries, const bool *_Nullable clipping, LoomRowPart *_Nullable parts, size_t length,
                                   LoomRowBatch *_Nullable batch, LoomRowEvent event, LoomGradientTrack *_Nullable gradient, LoomFlightTrack *_Nullable flight, LoomHostedClip *_Nullable clip, const LoomLayerPose *_Nullable pose,
                                   LoomSlotPlayback *_Nullable slot, double *_Nullable samples, size_t sampleCount);
typedef struct {
    LoomLayerPose pose;
    intptr_t counts[10];
    double duration, delay, repeats, maxDuration, maxRepeats, maxBlur, down;
    bool joins, holds, reverses;
} LoomLayerMirror;
LoomBridgeAnswer loom_host_keyframes(const uint8_t *_Nullable input, size_t count, uint8_t *_Nullable out, size_t capacity,
                                     const LoomLayerMirror *_Nullable mirror, const double *_Nullable x, const double *_Nullable y,
                                     const double *_Nullable scale, const double *_Nullable sx, const double *_Nullable sy,
                                     const double *_Nullable rotation, const double *_Nullable opacity, const double *_Nullable radius,
                                     const double *_Nullable blur, const double *_Nullable times);
LoomParsedCurve loom_curve_value(const uint8_t *_Nonnull data, size_t length);
typedef struct { double x, y; LoomControlRect bounds; } LoomLayerCoordinates;
typedef struct {
    LoomLayerCoordinates model, shown;
    LoomControlRect start, end;
    double time, inherited, begin, duration, speed, offset, repeats, repeatDuration, fraction;
    size_t count, lower, upper;
    uint8_t property;
    bool grouped, reverses, removes, before, after, discrete, additive, hasFrom, hasTo, active, segment;
} LoomLayerMoment;
static const uint8_t LoomPositionXY = 1, LoomPositionX = 2, LoomPositionY = 3, LoomBoundsRect = 4, LoomBoundsOrigin = 5,
                     LoomBoundsX = 6, LoomBoundsY = 7, LoomBoundsWidth = 8, LoomBoundsHeight = 9;
LoomParsedCurve loom_curve_continue(LoomParsedCurve curve, double distance, double remaining, double next,
                                    LoomLayerMoment *_Nullable moment, const double *_Nullable times, size_t count);

/* All threads share one table of timelines: any thread may make, step and free one. Calls on the same timeline are made one at a time. */
/* input and output are arrays of 64-bit words, count and length are in bytes */
LoomBridgeAnswer loom_clock_timeline_step(uint64_t handle, const uint64_t *_Nonnull input, size_t count, uint64_t *_Nonnull inout_words, size_t length);

#endif
