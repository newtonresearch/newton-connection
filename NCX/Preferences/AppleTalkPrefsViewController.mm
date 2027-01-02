/*
	File:		AppleTalkPrefsViewController.mm

	Contains:	AppleTalk preferences view controller for the NCX app.
*/

#import "AppleTalkPrefsViewController.h"
#import "NCAppleTalk.h"

@implementation AppleTalkPrefsViewController

- (void)viewDidLoad {
	[super viewDidLoad];
	[NSNotificationCenter.defaultCenter addObserver:self
														selector:@selector(showState:)
															 name:kAppleTalkDidChangeNotification
														  object:nil];
	[self showState:nil];
}

- (void)dealloc {
	[NSNotificationCenter.defaultCenter removeObserver:self];
}

- (void)showState:(NSNotification *)inNotification {
	NCAppleTalk * appleTalk = NCAppleTalk.shared;
	BOOL isWanted = [self.sharedUserDefaults boolForKey:kAppleTalkPref];
	enableCheckbox.state = isWanted && appleTalk.isAvailable ? NSOnState : NSOffState;
	// while starting we don't know the helper's process yet, so can't stop it
	enableCheckbox.enabled = appleTalk.isAvailable && !appleTalk.isStarting;
	statusField.stringValue = appleTalk.status;
}

- (IBAction)updateAppleTalk:(id)sender {
	BOOL isWanted = enableCheckbox.state == NSOnState;
	[self.sharedUserDefaults setBool:isWanted forKey:kAppleTalkPref];
	if (isWanted)
		[NCAppleTalk.shared start];
	else
		[NCAppleTalk.shared stop];
	[self showState:nil];
}

@end
