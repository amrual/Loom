#ifndef LOOM_PICTURE_H
#define LOOM_PICTURE_H
#include "loom_bridge.h"

LoomBridgeAnswer loom_picture_quote_slice(size_t width, size_t height, double w, double h, double radius, double line, double title, uint32_t fill, uint32_t header, uint32_t tint, uint64_t secondary, uint64_t tertiary, double x, double y, double wide, double tall);
LoomBridgeAnswer loom_picture_vector(size_t width, size_t height, uint32_t current, uint64_t tint, const uint8_t *_Nonnull vector, size_t length);
LoomBridgeAnswer loom_picture_bgra(size_t width, size_t height, size_t stride, const uint8_t *_Nonnull pixels, size_t length);
LoomBridgeAnswer loom_picture_draw(size_t width, size_t height, bool opaque, const double *_Nullable program, size_t count, const uint64_t *_Nullable images, size_t image_count);
typedef struct { size_t width, height, stride; } LoomPictureRows;
LoomBridgeAnswer loom_picture_png(LoomPictureRows rows, bool rgba, const uint8_t *_Nullable pixels, size_t length);
bool loom_picture_draw_into(LoomPictureRows rows, bool opaque, const double *_Nullable program, size_t count, const uint64_t *_Nullable images, size_t image_count, uint8_t *_Nonnull output, size_t length);
bool loom_picture_draw_one(LoomPictureRows rows, bool opaque, const double *_Nullable program, size_t count, LoomPictureRows source, const uint8_t *_Nonnull pixels, size_t pixel_count, uint8_t *_Nonnull output, size_t length);
typedef struct { size_t first_column, end_column, first_row, end_row; bool crisp; } LoomPictureClip;
LoomBridgeAnswer loom_picture_paint(uint64_t id, bool opaque, LoomPictureClip clip, const float *_Nullable mask, size_t mask_count, const double *_Nullable program, size_t count, const uint64_t *_Nullable images, size_t image_count);
bool loom_picture_coverage(size_t width, size_t height, bool even_odd, const double *_Nullable program, size_t count, float *_Nonnull output, size_t length);
bool loom_picture_read(uint64_t id, uint8_t *_Nonnull output, size_t length);

typedef struct { double x, y, width, height; } LoomPictureRect;
typedef struct { double a, b, c, d, tx, ty; } LoomPictureTransform;
typedef struct { LoomPictureRect frame; double radius; uint32_t bits; } LoomPictureCorners;
enum { LOOM_PICTURE_NEAREST = 1, LOOM_PICTURE_TINT = 2, LOOM_PICTURE_CLIP = 4 };
typedef struct { float blue, green, red, alpha; } LoomPicturePixel;
enum { LOOM_PICTURE_PUSH, LOOM_PICTURE_OVER, LOOM_PICTURE_KEEP_ALPHA, LOOM_PICTURE_CROSS };

typedef struct {
    LoomPictureRect frame, played, picture, path, page, previous;
    LoomPictureTransform transform;
    LoomPicturePixel fill, border;
    double anchorX, anchorY, slideX, slideY, scrollX, scrollY, radius, width, opacity, part;
    size_t first, count, mask;
    uint32_t corners;
    bool hidden, protectedContent, clips, hard, gradient, hasFill, hasBorder, hasPicture, hasPath, hasPage, hasPrevious;
} LoomPictureHostLayer;
typedef struct { LoomPictureRect frame; bool hasPage; } LoomPictureHostArea;
enum { LOOM_HOST_GRADIENT, LOOM_HOST_PATH, LOOM_HOST_PAGE, LOOM_HOST_PICTURE, LOOM_HOST_PREVIOUS };
typedef struct {
    LoomPictureTransform transform;
    LoomPictureCorners clip;
    LoomPictureRect frame;
    double scale;
    uint32_t kind;
    bool clipped;
} LoomPictureHostPaint;
typedef LoomPictureHostLayer (*LoomPictureHostRead)(uint64_t host, size_t index, bool measuring);
typedef void (*LoomPictureHostDraw)(uint64_t host, size_t index, LoomPictureHostPaint paint);

LoomPictureRect loom_picture_host_frame(LoomPictureRect frame, double ax, double ay, LoomPictureTransform transform,
                                        double dx, double dy, LoomPictureRect played);
LoomPictureRect loom_picture_host_view(LoomPictureRect own, LoomPictureRect frame, double ax, double ay, LoomPictureTransform transform,
                                       bool transforms, LoomPictureRect played, LoomPictureRect pressed, LoomPictureTransform slot, bool follows);
LoomPictureRect loom_picture_host_fit(uint32_t kind, double w, double h, double width, double height);
LoomPictureRect loom_picture_host_align(LoomPictureRect frame, double scale);
LoomPictureHostArea loom_picture_host_area(uint64_t host, LoomPictureHostRead _Nonnull read, bool snapshot, LoomPictureRect visible, double scale);
bool loom_picture_host_draw(uint64_t host, LoomPictureHostRead _Nonnull read, LoomPictureHostDraw _Nonnull draw, uint64_t canvas, LoomPictureTransform transform, float opacity, bool capture, bool snapshot);
typedef struct { uint64_t key; LoomPictureRect device, frame; size_t width, height; uint32_t kind; } LoomPictureTile;
enum { LOOM_TILE_PAINT = 1, LOOM_TILE_RETIRE, LOOM_TILE_CLEAR, LOOM_TILE_UPDATE, LOOM_TILE_SHOW };
LoomBridgeAnswer loom_picture_tiles_open(void);
bool loom_picture_tiles_stale(uint64_t id);
void loom_picture_tiles_invalidate(uint64_t id, bool whole, LoomPictureRect rect);
void loom_picture_tiles_prepare(uint64_t id, double width, double height, double scale, bool planned, LoomPictureRect view);
LoomPictureTile loom_picture_tiles_next(uint64_t id);
void loom_picture_tiles_painted(uint64_t id, uint64_t canvas);
uint32_t loom_picture_tiles_read(uint64_t id, uint64_t key, uint8_t *_Nonnull output, size_t length);
LoomBridgeAnswer loom_picture_layer_open(LoomPictureRect frame);
typedef struct { LoomBridgeAnswer layer; LoomPictureRect frame; double scale; } LoomPictureFit;
LoomPictureFit loom_picture_layer_fit(LoomPictureRect area, double scale);
bool loom_picture_layer_image(uint64_t layer, uint64_t image, LoomPictureRect frame, LoomPictureTransform transform, uint32_t flags, uint32_t tint_rgba, LoomPictureCorners clip);
bool loom_picture_layer_image_color(uint64_t layer, uint64_t image, LoomPictureRect frame, LoomPictureTransform transform, uint32_t flags, LoomPicturePixel premultiplied_tint, LoomPictureCorners clip);
bool loom_picture_layer_border(uint64_t layer, LoomPictureTransform transform, LoomPictureCorners outer, double width, LoomPicturePixel premultiplied_color);
typedef struct { uint32_t kind; double start_x, start_y, end_x, end_y; } LoomPictureGradient;
typedef struct { LoomPicturePixel fill, stroke; double width, miter, start, end; uint32_t cap, join; bool even_odd; } LoomPicturePathStyle;
bool loom_picture_layer_gradient(uint64_t layer, LoomPictureTransform transform, LoomPictureCorners clip, LoomPictureGradient line, const float *_Nullable bgra, size_t components, const double *_Nullable places, size_t stops);
bool loom_picture_layer_path(uint64_t layer, LoomPictureTransform transform, LoomPicturePathStyle style, const double *_Nullable elements, size_t count);
bool loom_picture_layer_corners(uint64_t layer, LoomPictureTransform transform, LoomPictureCorners clip);
bool loom_picture_layer_group(uint64_t layer, uint32_t operation, float opacity);
LoomBridgeAnswer loom_picture_layer_bitmap(uint64_t layer);
LoomBridgeAnswer loom_picture_layer_copy(uint64_t layer);
bool loom_picture_layer_keep_round(uint64_t layer, LoomPictureTransform inverse, double unit, LoomPictureCorners clip);
uint32_t loom_picture_layer_read(uint64_t layer, uint8_t *_Nonnull out, size_t length);
enum { LOOM_INK_SAVE, LOOM_INK_RESTORE, LOOM_INK_FILL_COLOR, LOOM_INK_STROKE_COLOR, LOOM_INK_WIDTH, LOOM_INK_CAP, LOOM_INK_JOIN };
bool loom_picture_layer_ink_state(uint64_t layer, uint32_t operation, double value, LoomPicturePixel color);
bool loom_picture_layer_ink_transform(uint64_t layer, LoomPictureTransform transform);
typedef struct { LoomPictureRect frame; double scale; } LoomInkBounds;
LoomInkBounds loom_picture_layer_ink_bounds(uint64_t layer);
enum { LOOM_INK_CLIP, LOOM_INK_FILL, LOOM_INK_STROKE, LOOM_INK_DASH };
enum { LOOM_INK_RECT, LOOM_INK_ELLIPSE, LOOM_INK_PATH };
bool loom_picture_layer_ink_shape(uint64_t layer, uint32_t operation, uint32_t kind, LoomPictureRect rect,
                                  double width, const double *_Nullable elements, size_t count);
enum { LOOM_INK_MASK, LOOM_INK_TEXT, LOOM_INK_IMAGE };
bool loom_picture_layer_pixels(uint64_t layer, LoomPictureRows rows, const uint8_t *_Nonnull pixels, size_t length, LoomPictureRect frame,
                               LoomPictureTransform transform, uint32_t flags, LoomPicturePixel tint, LoomPictureCorners clip);
bool loom_picture_layer_ink_image(uint64_t layer, LoomPictureRows rows, const uint8_t *_Nonnull pixels, size_t length,
                                 uint32_t operation, LoomPictureRect frame);
uint32_t loom_picture_layer_coverage(LoomPictureRect rect, bool even_odd, const double *_Nonnull points, size_t count, float *_Nonnull out, size_t length);
#endif
