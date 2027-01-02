#ifndef LOOM_PIXELS_H
#define LOOM_PIXELS_H

#include "loom_bridge.h"

uint32_t loom_pixels_draw(const double *_Nonnull program, size_t count, const uint8_t *_Nonnull images, size_t image_length,
                          uint8_t *_Nonnull pixels, size_t length);

typedef struct {
    float radius, radius_y, within[4];
    double width, height, scale;
    uint8_t has_rect, extends_edges, linear_light, grayscale;
} LoomPixelBlur;

typedef struct { size_t width, height; } LoomPixelSize;

uint32_t loom_pixels_blur(uint8_t *_Nonnull pixels, size_t length, LoomPixelSize *_Nullable size, size_t stride,
                          const LoomPixelBlur *_Nonnull passes, size_t count);

#endif
