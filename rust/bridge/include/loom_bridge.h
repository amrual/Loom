#ifndef LOOM_BRIDGE_H
#define LOOM_BRIDGE_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#define LOOM_BRIDGE_DONE 0u
#define LOOM_BRIDGE_REFUSED 1u
#define LOOM_BRIDGE_FAILED 2u

#define LOOM_PAGE_ABSENT 1u
#define LOOM_PAGE_BUSY 2u
#define LOOM_PAGE_STALE 3u
#define LOOM_PAGE_AMBIGUOUS 4u
#define LOOM_PAGE_INVALID 5u
#define LOOM_PAGE_UNAVAILABLE 6u
#define LOOM_PAGE_PENDING 7u
#define LOOM_PAGE_TIMER_LIMIT 8u
#define LOOM_PAGE_FRAME_LIMIT 9u
#define LOOM_PAGE_TIME_LIMIT 10u
#define LOOM_PAGE_ELEMENT_LIMIT 11u
#define LOOM_PAGE_ACTION_LIMIT 12u
#define LOOM_PAGE_EXPRESSION_LIMIT 13u
#define LOOM_PAGE_ARENA_LIMIT 14u
#define LOOM_PAGE_STATE_LIMIT 15u

typedef struct { uint64_t id; size_t length; uint32_t state; uint32_t reason; } LoomBridgeAnswer;

bool loom_bridge_read(uint64_t id, uint8_t *_Nonnull buffer, size_t length);
bool loom_bridge_free(uint64_t id);

typedef struct { uint64_t picture; double time; } LoomReelFrame;
typedef struct {
    uint64_t first;
    uint32_t count, piece, width, height;
    bool preview;
} LoomReelInstallation;
typedef struct {
    double width, height, scale;
    LoomReelInstallation installed;
    bool shown, reduced, changed, resized, same_source, same_tint;
} LoomReelView;
typedef struct {
    double offset, duration;
    size_t start, count;
    uint64_t number;
} LoomReelTrack;
typedef struct {
    uint32_t kind;
    double radius, edge, length, from, to, seconds;
} LoomReelOutline;
typedef struct {
    uint32_t count, passes, flags, total, end_frame, length, piece;
    uint64_t number;
    double seconds, elapsed, step;
    uint32_t width, height;
    bool clear, cancel_outline, tint, reuse;
    size_t rest;
    double wake;
    float repeats;
    uint64_t retire_before;
    LoomReelInstallation installation;
    LoomReelOutline outline;
    LoomReelTrack current, following;
} LoomReel;
typedef struct { uint32_t kind; uint32_t key_length; uint64_t request; uint32_t width; uint32_t height; uint32_t first; uint32_t count; uint32_t step; } LoomReelAsk;
LoomReel loom_reel_show(uint64_t element, const uint8_t *_Nullable name, size_t length, LoomReelView view, LoomReelFrame *_Nullable numbers, size_t count);
LoomReelAsk loom_reel_take_ask(uint8_t *_Nonnull key, size_t length);
void loom_reel_opened(uint64_t request, const uint8_t *_Nonnull key, size_t length, uint32_t width, uint32_t height, size_t frames, uint32_t rate, bool tintable);
bool loom_reel_delivered(uint64_t request, size_t row_bytes, const uint8_t *_Nullable bytes, size_t length, uint64_t *_Nullable numbers, size_t count);
size_t loom_reel_released(uint64_t *_Nonnull numbers, size_t count);

#endif
