/*
	File:		NCAppleTalk.h

	Contains:	Runs the helper that lets a Newton dock over AppleTalk.
*/

#import <Cocoa/Cocoa.h>

/*------------------------------------------------------------------------------
	N C A p p l e T a l k
	macOS no longer has AppleTalk. The helper dock-appletalk provides it: it
	advertises this Mac to Newtons, and passes their connection on to our own
	TCP/IP endpoint. Its source is in the AppleTalk folder.
	To be used on the main thread.
------------------------------------------------------------------------------*/

// posted when any of the properties may have changed
#define kAppleTalkDidChangeNotification @"AppleTalkDidChange"

@interface NCAppleTalk : NSObject

@property(class,readonly) NCAppleTalk * shared;
// was the helper built into this copy of the application?
@property(readonly) BOOL isAvailable;
// the helper is running, or about to
@property(readonly) BOOL isOn;
@property(readonly) BOOL isStarting;
// for the preferences
@property(readonly) NSString * status;

// asks for an administrator's password if need be; cancelling that turns the preference off
- (void)start;
- (void)stop;

@end
