#import "VirtualDisplay.h"
#import <AppKit/AppKit.h>

@interface CGVirtualDisplayDescriptor : NSObject
@property unsigned int maxPixelsWide, maxPixelsHigh, vendorID, productID, serialNum;
@property(copy) NSString *name;
@property CGSize sizeInMillimeters;
@property CGPoint redPrimary, greenPrimary, bluePrimary, whitePoint;
@property(strong) dispatch_queue_t queue;
@end

@interface CGVirtualDisplayMode : NSObject
- (instancetype)initWithWidth:(unsigned)width height:(unsigned)height refreshRate:(double)hz;
@end

@interface CGVirtualDisplaySettings : NSObject
@property unsigned int hiDPI;
@property(copy) NSArray *modes;
@end

@interface CGVirtualDisplay : NSObject
- (instancetype)initWithDescriptor:(CGVirtualDisplayDescriptor *)descriptor;
- (BOOL)applySettings:(CGVirtualDisplaySettings *)settings;
@property(readonly) CGDirectDisplayID displayID;
@end

static CGVirtualDisplay *held;

void hop_virtual_display_release(void) { held = nil; }

static CGVirtualDisplaySettings *hop_settings(unsigned int wide, unsigned int high, double rate, int hidpi) {
  unsigned int scale = hidpi ? 2 : 1;
  CGVirtualDisplaySettings *settings = [NSClassFromString(@"CGVirtualDisplaySettings") new];
  settings.hiDPI = hidpi ? 1 : 0;
  settings.modes = @[ [[NSClassFromString(@"CGVirtualDisplayMode") alloc] initWithWidth:wide / scale height:high / scale refreshRate:rate] ];
  return settings;
}

static NSArray<NSNumber *> *hop_physical_displays(CGDirectDisplayID virtualDisplay) {
  uint32_t count = 0;
  CGDirectDisplayID storage[16];
  CGDirectDisplayID *ids = storage;
  if (CGGetOnlineDisplayList(16, storage, &count) != kCGErrorSuccess) return @[];
  NSMutableArray<NSNumber *> *all = [NSMutableArray arrayWithCapacity:count];
  [[NSIndexSet indexSetWithIndexesInRange:NSMakeRange(0, count)] enumerateIndexesUsingBlock:^(NSUInteger index, BOOL *stop) {
    [all addObject:@(ids[index])];
  }];
  return [all filteredArrayUsingPredicate:[NSPredicate predicateWithBlock:^BOOL(NSNumber *display, NSDictionary *bindings) {
    return display.unsignedIntValue != virtualDisplay;
  }]];
}

static void hop_mirror_physical_onto(CGDirectDisplayID virtualDisplay) {
  CGDisplayConfigRef config;
  if (CGBeginDisplayConfiguration(&config) != kCGErrorSuccess) return;
  [hop_physical_displays(virtualDisplay) enumerateObjectsUsingBlock:^(NSNumber *display, NSUInteger index, BOOL *stop) {
    CGConfigureDisplayMirrorOfDisplay(config, display.unsignedIntValue, virtualDisplay);
  }];
  CGCompleteDisplayConfiguration(config, kCGConfigureForSession);
}

CGDirectDisplayID hop_virtual_display_create(unsigned int wide, unsigned int high, double rate, int hidpi, int mirror_physical) {
  if (held && CGDisplayIsActive(held.displayID)) return held.displayID;
  held = nil;
  if (!NSClassFromString(@"CGVirtualDisplay") || !NSClassFromString(@"CGVirtualDisplayMode") || !NSClassFromString(@"CGVirtualDisplaySettings")) return 0;
  CGVirtualDisplayDescriptor *descriptor = [NSClassFromString(@"CGVirtualDisplayDescriptor") new];
  descriptor.name = @"screen-hop";
  descriptor.queue = dispatch_get_main_queue();
  descriptor.vendorID = 0x5348;
  descriptor.productID = wide;
  descriptor.serialNum = 0x4F50;
  descriptor.maxPixelsWide = wide;
  descriptor.maxPixelsHigh = high;
  descriptor.sizeInMillimeters = CGSizeMake(wide * 0.1166 * (hidpi ? 1 : 2), high * 0.1166 * (hidpi ? 1 : 2));
  descriptor.redPrimary = CGPointMake(.68, .32);
  descriptor.greenPrimary = CGPointMake(.265, .69);
  descriptor.bluePrimary = CGPointMake(.15, .06);
  descriptor.whitePoint = CGPointMake(.3127, .329);
  CGVirtualDisplay *display = [[NSClassFromString(@"CGVirtualDisplay") alloc] initWithDescriptor:descriptor];
  BOOL applied = [display applySettings:hop_settings(wide, high, rate, hidpi)] || (rate != 60 && [display applySettings:hop_settings(wide, high, 60, hidpi)]);
  held = applied ? display : nil;
  if (applied && mirror_physical) hop_mirror_physical_onto(display.displayID);
  return applied ? display.displayID : 0;
}
