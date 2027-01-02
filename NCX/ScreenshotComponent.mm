/*
	File:		ScreenshotComponent.mm

	Contains:	Implementation of the NCX screenshot controller.
					Display Newton screen shot in a window and copy it to the pasteboard.

	Written by:	Newton Research, 2009.
*/

#import "ScreenshotComponent.h"
#import "NCDockProtocolController.h"
#import "NCDocument.h"


@implementation NCScreenshotComponent

/*------------------------------------------------------------------------------
	Initialize ivars for new connection session.
	Args:		inSession
	Return:	--
------------------------------------------------------------------------------*/

- (id)initWithProtocolController:(NCDockProtocolController *)inController {
	if (self = [super initWithProtocolController: inController]) {
		isScreenshotExtensionInstalled = NO;
		// we outlive the connection, but the Newton forgets the extensions when it ends
		[NSNotificationCenter.defaultCenter addObserver:self
															selector:@selector(disconnected:)
																 name:kDockDidDisconnectNotification
															  object:nil];
	}
	return self;
}

- (void)dealloc {
	[NSNotificationCenter.defaultCenter removeObserver:self];
}

- (void)disconnected:(NSNotification *)inNotification {
	isScreenshotExtensionInstalled = NO;
	isCapturing = NO;
}


/*------------------------------------------------------------------------------
	Return the event command tags handled by this component.
	Args:		--
	Return:	array of strings
------------------------------------------------------------------------------*/

- (NSArray *)eventTags
{
	return [NSArray arrayWithObjects:@"SCRN",	// kDDoRequestScreenCapture -- UI screen shot button pressed
												@"SNAP",	// kDDoTakeScreenshot -- UI camera shutter button pressed
												@"NSCR",	// kDDoCancelScreenCapture -- UI cancelled
												@"SCST",	// kDDoCheckScreenCapture -- time to check whether it’s still on
												nil ];
}


/*------------------------------------------------------------------------------
	If we haven’t loaded the screenshot extensions this session
	then load it now.
	Args:		--
	Return:	--
------------------------------------------------------------------------------*/

- (void)installScreenshotExtensions {
	if (!isScreenshotExtensionInstalled) {
		[self.dock.session loadExtension:@"scrn"];
		[self.dock.session loadExtension:@"snap"];
		isScreenshotExtensionInstalled = YES;
	}
}


/*------------------------------------------------------------------------------
	N e w t o n   D o c k   I n t e r f a c e
------------------------------------------------------------------------------*/

/*------------------------------------------------------------------------------
	Call a screenshot extension.
	The user may click something in the UI while we wait for the reply, which
	queues a desktop event: put any such event back for the event loop.
	Args:		inId
				inArgs
	Return:	the event sent in reply
------------------------------------------------------------------------------*/

- (NCDockEvent *)callScreenshotExtension:(EventType)inId with:(RefArg)inArgs {
	NSMutableArray<NCDockEvent *> * others = [NSMutableArray array];
	NCDockEvent * evt = [self.dock.session callExtension:inId with:inArgs];
	while (evt.tag != kDResult && evt.tag != 'shot') {
		[others addObject:evt];
		if (evt.tag == kDDisconnect)
			break;	// there will be no reply
		evt = [self.dock.session receiveEvent:kDAnyEvent];
	}
	for (NCDockEvent * other in others)
		[self.dock.session requeueEvent:other];
	return evt;
}


/*------------------------------------------------------------------------------
	Check every so often whether screen capture is still on: the user can stop
	it from the Newton’s notify icon, and the Newton doesn’t tell us.
	Args:		--
	Return:	--
------------------------------------------------------------------------------*/

- (void)checkLater {
	if (isCheckQueued)
		return;
	isCheckQueued = YES;
	dispatch_after(dispatch_time(DISPATCH_TIME_NOW, 2 * NSEC_PER_SEC), dispatch_get_main_queue(), ^{
		isCheckQueued = NO;
		if (isCapturing)
			[self.dock.session doEvent:kDDoCheckScreenCapture];
	});
}


#pragma mark Desktop Event Handlers

/*------------------------------------------------------------------------------
	Request a screen capture session.
				kDDoRequestScreenCapture
	Args:		inEvent
	Return:	--
------------------------------------------------------------------------------*/

- (void)do_SCRN:(NCDockEvent *)inEvent {
	newton_try
	{
		[self.dock setDesktopControl: YES];
		[self installScreenshotExtensions];

		// We need to hide the Newton’s Dock icon slip so we can take a shot of the Newton’s screen.
		// This is done thru a protocol extension.
		// Newton will reply with 'dres' == noErr if screenshot is activated,
		// or dres == -28010 if there’s no Toolkit app to be found.
		RefVar isCaptureWanted(TRUEREF);
		NCDockEvent * evt = [self callScreenshotExtension:'scrn' with:isCaptureWanted];
		isCapturing = (evt.tag == kDResult && evt.value == noErr);
		if (isCapturing)
			[self checkLater];
		[self.dock screenshotActivated:evt];
	}
	newton_catch_all
	{
		NewtonErr err = (NewtonErr)(long)CurrentException()->data;
		self.dock.statusText = [NSString stringWithFormat:@"Exception %s (%d) occurred during screen capture activation.", CurrentException()->name, err];
	//	need to cancel screenshot
	}
	end_try;
}


/*------------------------------------------------------------------------------
	Perform yer actual screen capture.
				kDDoTakeScreenshot
	Args:		inEvent
	Return:	--
------------------------------------------------------------------------------*/

- (void)do_SNAP:(NCDockEvent *)inEvent {
	newton_try
	{
		// This is done thru a protocol extension that calls a function in the Toolkit app.
		// Newton will reply with 'shot' and screen shot data,
		// or dres == -28010 if there’s no Toolkit app to be found.
		NCDockEvent * evt = [self callScreenshotExtension:'snap' with:RA(NILREF)];
		[self.dock screenshotReceived:evt];
	}
	newton_catch_all
	{
		NewtonErr err = (NewtonErr)(long)CurrentException()->data;
		self.dock.statusText = [NSString stringWithFormat:@"Exception %s (%d) occurred during screen capture.\n", CurrentException()->name, err];
	//	need to cancel screenshot
	}
	end_try;
}


/*------------------------------------------------------------------------------
	Cancel screen capture session.
				kDDoCancelScreenCapture
	Args:		inEvent
	Return:	--
------------------------------------------------------------------------------*/

- (void)do_NSCR:(NCDockEvent *)inEvent {
	newton_try
	{
		// calling 'scrn' extension w/o data stops screen capture, if it’s on
		isCapturing = NO;
		/*NCDockEvent * evt =*/ [self callScreenshotExtension:'scrn' with:RA(NILREF)];
		/*NSAssert(evt.tag == 'dres', @"expected kDResult");*/
		[self.dock setDesktopControl:NO];	// will also restore endpoint timeout
	}
	newton_catch_all
	{
		NewtonErr  err = (NewtonErr)(long)CurrentException()->data;
		self.dock.statusText = [NSString stringWithFormat:@"Exception %s (%d) occurred during screen capture cancellation.\n", CurrentException()->name, err];
	//	need to cancel screenshot
	}
	end_try;
}


/*------------------------------------------------------------------------------
	Check whether the user has stopped screen capture on the Newton.
	If so relinquish control, so the Newton shows its Dock slip again.
				kDDoCheckScreenCapture
	Args:		inEvent
	Return:	--
------------------------------------------------------------------------------*/

- (void)do_SCST:(NCDockEvent *)inEvent {
	if (!isCapturing)
		return;
	newton_try
	{
		RefVar query(MAKEINT(0));
		NCDockEvent * evt = [self callScreenshotExtension:'scrn' with:query];
		if (evt.tag == kDResult && evt.value != noErr) {
			isCapturing = NO;
			[self.dock setDesktopControl:NO];	// will also restore endpoint timeout
			[self.dock screenshotStopped];
		} else {
			[self checkLater];
		}
	}
	newton_catch_all
	{
		isCapturing = NO;
	}
	end_try;
}


@end
