#ifndef LOOM_PICTURE_H
#define LOOM_PICTURE_H
#include "loom_bridge.h"

LoomBridgeAnswer loom_picture_quote_slice(size_t width, size_t height, double w, double h, double radius, double line, double title, uint32_t fill, uint32_t header, uint32_t tint, uint64_t secondary, uint64_t tertiary, double x, double y, double wide, double tall);
typedef struct { double x, y, width, height; } LoomPictureRect;
typedef struct {
    double sx, sy, tx, ty;
    LoomPictureRect plate;
    double radius;
    uint32_t color;
} LoomVectorPlacement;
typedef struct {
    double size[2], destination[2], transform[4], scale;
    intptr_t pixels[2], masks[2][2], first, last, selected;
    uint8_t action, prepared;
    bool device, valid;
} LoomIconRequest;
static const uint8_t LoomIconSize = 0, LoomIconScales = 1, LoomIconPrepare = 2, LoomIconMask = 3;
LoomBridgeAnswer loom_picture_vector(size_t width, size_t height, uint32_t current, uint64_t tint, LoomVectorPlacement placement, const uint8_t *_Nonnull vector, size_t length);
typedef struct { size_t width, height, stride; } LoomPictureRows;
LoomBridgeAnswer loom_picture_png(LoomPictureRows rows, bool rgba, const uint8_t *_Nullable pixels, size_t length);

typedef struct { double a, b, c, d, tx, ty; } LoomPictureTransform;
typedef struct { float blue, green, red, alpha; } LoomPicturePixel;

typedef struct { double width, height, scale; uint32_t gravity; bool minifyNearest, magnifyNearest; } LoomLayerImage;
typedef struct {
    LoomPictureRect frame, played;
    LoomLayerImage picture;
    LoomPictureRect path, page, previous;
    LoomPictureTransform transform;
    LoomPicturePixel fill, border;
    double anchorX, anchorY, slideX, slideY, scrollX, scrollY, radius, width, opacity, part;
    size_t first, count, mask;
    uint32_t corners;
    bool hidden, protectedContent, clips, hard, gradient, hasFill, hasBorder, hasPicture, hasPath, hasPage, hasPrevious;
} LoomPictureHostLayer;
typedef struct { LoomBridgeAnswer answer; LoomPictureRect frame; double scale; size_t width, height; } LoomPictureCanvas;
typedef struct {
    LoomPictureCanvas canvas;
    LoomPictureRect area;
    LoomBridgeAnswer requests;
    uint64_t plan;
    uint32_t count;
    bool hasPage, reused;
} LoomPictureDrawingResult;
typedef LoomPictureHostLayer (*LoomPictureHostRead)(uint64_t host, size_t index, bool measuring);

LoomPictureDrawingResult loom_picture_host_draw(uint64_t host, LoomPictureHostRead _Nonnull read, uint64_t canvas, LoomPictureRect placement, double scale, float opacity, bool capture, bool snapshot, LoomPictureRect visible, LoomPictureRect cached);
typedef struct { uint64_t key; LoomPictureRect device, frame; size_t width, height; uint32_t kind; bool stale; LoomBridgeAnswer pixels; } LoomPictureTile;
enum { LOOM_TILE_PAINT = 1, LOOM_TILE_RETIRE, LOOM_TILE_CLEAR, LOOM_TILE_UPDATE, LOOM_TILE_SHOW };
bool loom_picture_tiles_invalidate(uint64_t id, bool whole, LoomPictureRect rect);
LoomBridgeAnswer loom_picture_tiles_prepare(uint64_t id, double width, double height, double scale, bool planned, LoomPictureRect view);
LoomPictureTile loom_picture_tiles_next(uint64_t id, bool painted, uint64_t canvas);
#define LOOM_TARGET_ACQUIRE 1u
#define LOOM_TARGET_RETURN 2u
#define LOOM_TARGET_CANCEL 3u
#define LOOM_TARGET_DRAIN 4u
#define LOOM_TARGET_RESERVE 5u
#define LOOM_TARGET_MIPMAP 6u
#define LOOM_TARGET_USAGE 7u
#define LOOM_TARGET_PLACE 8u
#define LOOM_TARGET_RENDERER 9u
#define LOOM_TARGET_RETIRE 10u
#define LOOM_TARGET_RELEASE 11u
#define LOOM_TARGET_NATIVE 12u
#define LOOM_TARGET_MASK 13u
#define LOOM_TARGET_DOCUMENT 14u
#define LOOM_TARGET_HEADLESS 15u
#define LOOM_TARGET_WINDOW 16u
#define LOOM_TARGET_BITMAP 17u
typedef struct {
    uint64_t pool;
    size_t limit, idleLimit, width, height, bytes, created, discard, reuse;
    uint32_t action;
    bool accepted, nearest;
    LoomLayerImage picture;
    size_t device, rendererDevice, generation, ticket;
    double idle, contentHeight;
    uint32_t rate;
    intptr_t bitsPerComponent;
    bool sharingStride;
} LoomPictureTarget;
LoomPictureCanvas loom_picture_layer_open(LoomPictureRect frame, double requested, bool fit, LoomPictureTarget *_Nullable target, LoomIconRequest *_Nullable icon);
LoomBridgeAnswer loom_picture_context_render(const uint8_t *_Nullable packet, size_t length);
#endif
