#ifndef LOOM_SPLIT_H
#define LOOM_SPLIT_H
#include "loom_scroll.h"

#define LOOM_SPLIT_NOTICE 1u
#define LOOM_SPLIT_LAYOUT 2u
#define LOOM_SPLIT_FORGET 3u
#define LOOM_SPLIT_BEGIN_RESIZE 4u
#define LOOM_SPLIT_END_RESIZE 5u
#define LOOM_SPLIT_OWN 6u
#define LOOM_SPLIT_WILL_APPEAR 7u
#define LOOM_SPLIT_DID_APPEAR 8u
#define LOOM_SPLIT_WILL_DISAPPEAR 9u
#define LOOM_SPLIT_DID_DISAPPEAR 10u
#define LOOM_SPLIT_UNMOUNT 11u
#define LOOM_SPLIT_RAISE 12u
#define LOOM_SPLIT_RESUME 13u
#define LOOM_SPLIT_SHIFT 14u
#define LOOM_SPLIT_HOST 15u
#define LOOM_SPLIT_SLOT 16u
#define LOOM_SPLIT_OVERLAY 17u
#define LOOM_SPLIT_DOCK 18u
#define LOOM_SPLIT_DRAW 19u
#define LOOM_SPLIT_HOLD 20u
#define LOOM_SPLIT_MOUNT 21u
#define LOOM_SPLIT_CURSOR 22u
#define LOOM_SPLIT_RESIZE 23u
#define LOOM_SPLIT_FOLD 24u

#define LOOM_SPLIT_ASK_LOOK 0u
#define LOOM_SPLIT_ASK_INSERT 1u
#define LOOM_SPLIT_ASK_REMOVE 2u
#define LOOM_SPLIT_ASK_PANE 3u
#define LOOM_SPLIT_ASK_MODE 4u
#define LOOM_SPLIT_ASK_RANGE 5u
#define LOOM_SPLIT_ASK_FOLD 6u
#define LOOM_SPLIT_ASK_SLIDE 7u
#define LOOM_SPLIT_ASK_BEGIN_SLIDE 8u
#define LOOM_SPLIT_ASK_LAYOUT 9u
#define LOOM_SPLIT_ASK_DOCK 10u
#define LOOM_SPLIT_ASK_STEP 11u
#define LOOM_SPLIT_ASK_DRAG 12u
#define LOOM_SPLIT_ASK_RELEASE 13u
#define LOOM_SPLIT_ASK_REQUEST 14u
#define LOOM_SPLIT_ASK_RESUME 15u

typedef struct { double top, leading, bottom, trailing; bool is_live; } LoomSplitInsets;
typedef struct { double width, height, now, list_minimum, content_minimum; bool folds, changes, hides_list, list_trails, right_to_left, resizes, reduces_motion, has_window, is_shown, awaits_layout, has_owner; LoomSplitInsets dock_insets; } LoomSplitHost;
typedef struct { double width, content_minimum; bool animated, floats, is_pop; } LoomSplitRequest;
typedef struct { bool is_covered, has_current, sees_current; } LoomSplitDocked;
typedef struct {
    LoomControlRect frame;
    LoomSplitInsets insets;
    LoomSplitRequest request;
    double min, max, collapsed_width;
    int64_t mode;
    size_t index;
    uint64_t pane;
    LoomSplitDocked docked;
    uint32_t kind;
    uint8_t phase;
    bool animated, is_on, sizes, is_accessory, trails;
} LoomSplitAsk;
typedef struct {
    LoomControlRect frame;
    double leading, trailing;
    uint64_t pane;
    uint32_t kind;
    uint8_t phase;
    bool animated, is_on, leaves, silent, is_current, empties, docks;
} LoomSplitAct;
typedef struct {
    LoomControlRect handle, slot, backdrop;
    LoomBridgeAnswer state, acts;
    double resize_x, resize_y, available;
    uint64_t current, docked;
    int64_t mode;
    bool is_automatic, is_folding, is_animating, runs, has_handle, has_slot, has_backdrop, has_accessory, asks_cursor, cursor_left;
} LoomSplitPlan;

LoomSplitPlan loom_split_tell(uint64_t id, uint64_t page, LoomSplitHost host, LoomSplitAsk ask, const LoomSplitInsets *_Nonnull panes, size_t count,
                             bool tokens_changed, const uint8_t *_Nonnull names, size_t length, const size_t *_Nonnull sizes, const double *_Nonnull values, size_t token_count);

#endif
