#ifndef LOOM_NAVIGATION_H
#define LOOM_NAVIGATION_H
#include "loom_scroll.h"

typedef struct { double width, exitX, leading, trailing, depth; } LoomStageInput;
typedef struct { double keep, inset; bool full; } LoomRouteInput;
typedef struct { double model, target, shown, duration; bool animated, layer, running, fade; } LoomStageMotion;
typedef struct { double travel, from, to; uint64_t turn; bool animate, stop, accepted; } LoomHeaderDeparture;
LoomHeaderDeparture loom_nav_header_departure(uint64_t header, LoomStageMotion motion);
bool loom_nav_header_done(uint64_t id, uint64_t turn);

typedef struct { bool animated, clears, shows_default, immediate, always, primary, main, requested; uint8_t style; } LoomStackPush;
typedef struct { uint64_t root; bool close, empty, shows_root, animated; } LoomStackTarget;
typedef struct { LoomBridgeAnswer state; uint64_t show, drop_after; size_t count, removed; uint8_t style, release; bool empty_back, unchanged; } LoomStackOutcome;
typedef struct { bool current, left; uint8_t departure; } LoomStackFinish;
typedef struct { LoomStageInput stage; LoomRouteInput incoming, outgoing; double base, section, shift, from, finger; bool push, attached; } LoomStackChange;
typedef struct { uint64_t turn; double incoming_from, incoming_to, outgoing_from, outgoing_to, duration, fade_duration; float incoming_backdrop, outgoing_backdrop, alpha; bool fades_incoming, parks_first, covers; } LoomStackPlan;
typedef struct { double active, previous, travelled, active_rest, previous_rest; float opacity; bool covers; } LoomStackSwipe;
LoomStackOutcome loom_stack_insert(uint64_t stack, uint64_t screen, intptr_t index, bool replace_root, uint64_t *_Nullable screens, size_t capacity);
LoomStackOutcome loom_stack_remove(uint64_t stack, uint64_t screen, uint64_t root, bool up_next, uint64_t *_Nullable screens, size_t capacity);
LoomStackOutcome loom_stack_keep(uint64_t stack, intptr_t index, LoomStackTarget target, uint64_t *_Nullable screens, size_t capacity);
LoomStackOutcome loom_stack_push(uint64_t stack, uint64_t screen, uint64_t root, LoomStackPush push, uint64_t *_Nullable screens, size_t capacity);
LoomStackOutcome loom_stack_back(uint64_t stack, uint8_t style, uint64_t default_empty, bool animated, bool main, bool always, bool forced, uint64_t *_Nullable screens, size_t capacity);
typedef struct { double keep; uint8_t style; bool attached, swiping, leaves; } LoomStackRequest;
typedef struct { uint64_t displayed; uint8_t motion; bool animated, abortsSwipe, removesPrevious; } LoomStackLock;
LoomStackLock loom_stack_lock(uint64_t stack, bool locked, LoomStackRequest request);
LoomStackPlan loom_stack_plan(uint64_t stack, uint64_t screen, LoomStackChange input);
LoomStackFinish loom_stack_finish(uint64_t stack, uint64_t turn, bool animated, bool keeps, bool previous_keeps);
bool loom_stack_unlock(uint64_t stack, uint64_t turn);
LoomStackSwipe loom_stack_swipe(LoomStageInput stage, LoomRouteInput active, LoomRouteInput previous, double shift, double delta);
typedef struct { LoomControlRect rect; double offset, keep; } LoomPagePlacement;
typedef struct { double width, height, host, inset, overflow, left, top, right, bottom, requested, reserve, bar; bool behind, absorbs, full, resize, show, swipe, update, tied; } LoomPageLayoutInput;
typedef struct { double distance, velocity, time, finger; uint8_t phase; bool back, moved, starts; } LoomSwipeUpdate;
LoomPagePlacement loom_nav_frame(LoomPageLayoutInput input);
LoomSwipeUpdate loom_nav_advance(LoomSwipeUpdate swipe, uint64_t event, double x, double y, double time, bool inverted, bool rtl, double width, bool flings);
typedef struct { double reserved, bottom, top, overflow; bool returns; } LoomHeaderStep;
LoomHeaderStep loom_nav_header(double reserved, double bottom, double height, double realHeight, uint64_t id);

#endif
