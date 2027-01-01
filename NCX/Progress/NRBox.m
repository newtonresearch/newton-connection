/*
	File:		NRBox.m

	Contains:	An NSBox with iTunes-like appearance.

	Written by:	Newton Research Group, 2012.
*/

#import "NRBox.h"


/* -----------------------------------------------------------------------------
	N R B o x
	When awoken, set up our font.
	Draw the box with a square frame, title above the box.
----------------------------------------------------------------------------- */

@implementation NRBox

/* -----------------------------------------------------------------------------
	A gray that depends on the appearance. Before macOS 10.15, always light.
----------------------------------------------------------------------------- */

static NSColor * Gray(CGFloat inLight, CGFloat inDark) {
	if (@available(macOS 10.15, *)) {
		return [NSColor colorWithName:nil dynamicProvider:^NSColor *(NSAppearance * appearance) {
			NSAppearanceName name = [appearance bestMatchFromAppearancesWithNames:@[NSAppearanceNameAqua, NSAppearanceNameDarkAqua]];
			return [NSColor colorWithCalibratedWhite:[name isEqualToString:NSAppearanceNameDarkAqua] ? inDark : inLight alpha:1.0];
		}];
	}
	return [NSColor colorWithCalibratedWhite:inLight alpha:1.0];
}

- (void) awakeFromNib {
	self.titleFont = [NSFont systemFontOfSize:18.0];	// could try [NSFont fontWithName:@"HelveticaNeue-Light" size:18.0] ?
	[self.titleCell setTextColor:NSColor.controlTextColor];
	if (self.boxType == NSBoxCustom) {
		self.fillColor = Gray(0.96, 0.18);
		self.borderColor = Gray(0.70, 0.35);
	}
}


- (void) drawRect: (NSRect) inRect {
	if (self.boxType == NSBoxCustom && self.borderType == NSLineBorder) {
		NSRect boxRect = self.borderRect;
		CGFloat wd = [self borderWidth];
		CGFloat insetWd = wd / 2.0;

		if (self.titlePosition != NSNoTitle) {
			NSDictionary * attrs = [[self.titleCell attributedStringValue] attributesAtIndex:0 effectiveRange:NULL];
			NSSize titleSize = [self.title sizeWithAttributes:attrs];
			NSRect titleRect = NSMakeRect(boxRect.origin.x + wd, 
													boxRect.origin.y + boxRect.size.height - titleSize.height - (wd * 2.0), 
													titleSize.width + (wd * 2.0), 
													titleSize.height);
			titleRect.size.width = MIN(titleRect.size.width, boxRect.size.width - (wd * 2.0));
			// reduce box height to allow for title
			boxRect.size.height -= (titleRect.size.height + 8);

			[self.title drawInRect:titleRect withAttributes:attrs];
		}

		[self.fillColor set];
		NSRectFill(boxRect);

		[self.borderColor set];
		NSFrameRectWithWidth(NSInsetRect(boxRect, insetWd, insetWd), 0.5);
	} else {
		[super drawRect:inRect];
	}
}

@end
