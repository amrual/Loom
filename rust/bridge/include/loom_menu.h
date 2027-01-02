#ifndef LOOM_MENU_H
#define LOOM_MENU_H
#include "loom_scroll.h"

typedef struct {
    bool hover, consumeOutside, blocksParent, windowKeyboard, inMenu, sidePanel, parentEvent, routed, expanded, inExpanded, top;
    double moved, held;
    bool hoverKnown, hoverInside;
} LoomMenuContext;
typedef struct { LoomControlRect frame; double width, gray, alpha, radius; } LoomMenuEdge;
typedef struct { LoomControlRect shape, backdrop, effect, host, content, hits; LoomMenuEdge rim, hairline; double ground; } LoomMenuPanelLayout;
LoomMenuPanelLayout loom_menu_layout(LoomControlRect bounds, LoomControlRect body, LoomControlRect collapsed, double radius, bool glass, bool hosts, bool dark);
typedef struct {
    LoomControlRect shown, row, button, source, parent, owner, screen;
    double x, y, pointerX, pointerY, width, height, rowWidth, rowHeight, panelWidth, panelHeight, stripWidth, stripHeight, extra;
    intptr_t event;
    bool numbered, bottom, stays, inside, full, rtl, outer;
} LoomMenuPlace;
typedef struct { LoomControlRect frame, panel, strip; double x, y, panelX, panelY, cursorX, cursorY, width, height; bool scrolls; } LoomMenuPlaced;
LoomMenuPlaced loom_menu_place(LoomMenuPlace place, double minWidth, double maxHeight, double screenWidth, double screenHeight, bool overlay, const double *_Nullable limits, size_t count);

typedef struct { LoomControlRect shape; double width, height, x, y, anchorX, anchorY, scale, radius, seconds; bool flipped, glass, strip; } LoomMenuGrowth;
typedef struct { double fraction, x, y, scale, opacity, radius, outer; LoomControlRect rect; double fadeStart, fadeEnd; } LoomMenuFrame;
typedef struct { size_t count; double seconds, band; bool unfolds, morphs; } LoomMenuGrown;
LoomMenuGrown loom_menu_reveal(LoomMenuGrowth growth, const uint8_t *_Nonnull reveal, size_t size, LoomMenuFrame *_Nonnull frames, size_t room);
typedef struct { uint64_t id, source; uint32_t title, equivalent; uint8_t flags; } LoomMenuRowText;
typedef struct { LoomBridgeAnswer stack; uint64_t revision, load; intptr_t selected, hovered, dismiss, childParent, present, level; double wake; intptr_t row; uint8_t action; bool selects, reveals, hovers, cleared, opens, swallow, interacted, consumeToken, routed; } LoomMenuStep;
typedef struct { uint64_t page; double x, y; bool inside; } LoomMenuPointerSpot;
// What an open menu asks for after a key or a deadline.
enum { LoomMenuAnswerPass, LoomMenuAnswerOpen, LoomMenuAnswerRest, LoomMenuAnswerHover, LoomMenuAnswerClose, LoomMenuAnswerShortcut, LoomMenuAnswerTaken, LoomMenuAnswerSelected, LoomMenuAnswerPick, LoomMenuAnswerEquivalent };
typedef struct { uint64_t page; double x, y, screenX, screenY; LoomControlRect submenu; bool handles, rested; } LoomMenuPointerEvent;
typedef struct { intptr_t parent; bool submenus, from; double x, y; bool keyboard; } LoomMenuOpening;
typedef struct { bool handles, leaves, inside; } LoomMenuExit;
typedef struct { double time; uint32_t modifiers; uint16_t code; bool rtl, repeated, priority, down; } LoomMenuStroke;
typedef struct { uint64_t request; intptr_t under; bool nonempty, sameSource, hasSource; } LoomMenuArrival;
typedef struct { bool empty, canLoad, keyboard; } LoomMenuChild;
typedef struct { uint32_t code; LoomMenuContext context; bool interacted; } LoomMenuSeen;
typedef struct { bool sameButton, drag, up; } LoomMenuOutside;
typedef struct { intptr_t kind; size_t level; intptr_t row; bool reveals, mouse, covered; LoomMenuOutside outside; LoomMenuOpening opening; LoomMenuPointerEvent pointer; LoomMenuExit exit; LoomMenuStroke stroke; LoomMenuArrival arrival; LoomMenuChild child; LoomMenuSeen seen; } LoomMenuEvent;
// What becomes of an event of the window system.
enum { LoomMenuRoutePass, LoomMenuRouteSwallow, LoomMenuRouteKey, LoomMenuRouteOutsideDrag, LoomMenuRouteClose, LoomMenuRouteCloseAsync, LoomMenuRouteCloseUnanimated, LoomMenuRouteCheckHover, LoomMenuRoutePick };
// What happened to an open menu; a kind reads only its own fields.
enum { LoomMenuEventRows, LoomMenuEventSelect, LoomMenuEventPointer, LoomMenuEventExited, LoomMenuEventDue, LoomMenuEventActivate, LoomMenuEventShortcut, LoomMenuEventKey, LoomMenuEventChild, LoomMenuEventLoaded, LoomMenuEventRoute, LoomMenuEventState, LoomMenuEventHit, LoomMenuEventPress, LoomMenuEventDrag, LoomMenuEventOutside };
LoomMenuStep loom_menu_stack(uint64_t stack, LoomMenuEvent event, const LoomMenuRowText *_Nullable rows, size_t count, const LoomMenuPointerSpot *_Nullable spots, size_t looked, const uint8_t *_Nullable text, size_t size, size_t *_Nullable path, size_t room);
#endif
