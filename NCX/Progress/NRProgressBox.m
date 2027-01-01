/*
	File:		NRProgressBox.m

	Contains:	A Yosemite-style (Safari, Xcode) progress box:
					round rect, filled white, thin blue progress gauge.

	Written by:	Newton Research Group, 2014.
*/

#import "NRProgressBox.h"


/* -----------------------------------------------------------------------------
	N R P r o g r e s s B o x

	No subviews here - we draw everything as needed.
	To update the box, set the properties required and set needsDisplay = YES
	TODO: Draw dimmed state?
----------------------------------------------------------------------------- */
@implementation NRProgressBox

- (void)drawRect:(NSRect)inRect {
	[NSGraphicsContext saveGraphicsState];

//	fill round rect with white
	NSRect bounds = NSInsetRect(self.bounds, 0.0, 1.0);

	NSBezierPath * path = [NSBezierPath bezierPathWithRoundedRect:bounds xRadius:3.5 yRadius:3.5];
	[self.borderColor setStroke];
	[path stroke];
	[self.fillColor setFill];
	[path fill];
// apply shadow?

// clip to round rect
	[path setClip];

	BOOL isActive = NO;

//	if progress bar required, fill with blue
	if (0.0 <= self.barValue && self.barValue <= 1.0) {
		isActive = YES;
	}
	if (isActive && (self.barValue > 0.0 || self.canCancel)) {
		NSRect bar = bounds;
		bar.size.height = 2.0;
		// a faint track along the whole bottom edge, so the bar doesn't appear to float
		[[NSColor.controlTextColor colorWithAlphaComponent:0.12] setFill];
		NSRectFillUsingOperation(bar, NSCompositingOperationSourceOver);
		bar.size.width *= self.barValue;
		[[NSColor colorWithCalibratedRed:0.086274 green:0.494117 blue:0.984313 alpha:1.0] setFill];
		NSRectFill(bar);
// we could draw the cancel button here rather than use an NSButton in the storyboard as we do at present
//		if (self.canCancel) {
//		// draw cancel button : if pressed, highlight it
//		}
	}

// write status text
	if (self.statusText && self.statusText.length > 0) {
		NSFont * font = [NSFont systemFontOfSize:11.0];
		NSMutableParagraphStyle * style = [[NSMutableParagraphStyle alloc] init];
		style.lineBreakMode = NSLineBreakByTruncatingTail;
		// the toolbar decides our height, so centre the text: its capitals, as that's what looks centred
		CGFloat baseline = NSMidY(bounds) - font.capHeight/2.0;
		NSRect box = NSInsetRect(bounds, 10.0, 0.0);
		box.size.height = 20.0;		// room for one line, drawn from the top
		box.origin.y = baseline + font.ascender - box.size.height;
		if (self.canCancel)
			box.size.width -= 24.0;		// leave room for the cancel button
		[self.statusText drawWithRect:box options:NSStringDrawingUsesLineFragmentOrigin attributes:@{ NSFontAttributeName:font,
																					 NSParagraphStyleAttributeName:style,
																					 NSForegroundColorAttributeName:NSColor.controlTextColor }];
		isActive = YES;
	}

	if (!isActive) {
	// draw Newton logo
		NSRect box = bounds;
		box.origin.x += box.size.width/2.0 - 11.0;
		box.origin.y = NSMidY(bounds) - 11.0;
		box.size.width = 22.0;
		box.size.height = 22.0;
		[[NSImage imageNamed:@"logo"] drawInRect:box];
	}

	[NSGraphicsContext restoreGraphicsState];
}

@end

