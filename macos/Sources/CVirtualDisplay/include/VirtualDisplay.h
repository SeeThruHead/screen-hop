#import <CoreGraphics/CoreGraphics.h>

CGDirectDisplayID hop_virtual_display_create(unsigned int pixels_wide, unsigned int pixels_high, double refresh_rate);

void hop_virtual_display_release(void);
