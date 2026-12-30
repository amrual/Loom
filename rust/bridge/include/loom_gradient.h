#ifndef LOOM_GRADIENT_H
#define LOOM_GRADIENT_H
#include "loom_vectors.h"

typedef struct { LoomVectorPoint start, end; double angle; uint8_t kind; } LoomGradientShape;
LoomGradientShape loom_gradient_shape(const char *_Nonnull kind, size_t length, LoomVectorPoint start, LoomVectorPoint end,
                                      LoomVectorPoint center, double angle, bool turned, double turn);
double loom_gradient_turn(double angle);
LoomVectorPoint loom_gradient_stretch(double x, double y, double u, double v, double width, double height);
#endif
