/*
	File:		AppleTalkPrefsViewController.h

	Contains:	AppleTalk preferences view controller for the NCX app.
*/

#import "NCPrefsViewController.h"

@interface AppleTalkPrefsViewController : NCPrefsViewController
{
	IBOutlet NSButton * enableCheckbox;
	IBOutlet NSTextField * statusField;
}

- (IBAction)updateAppleTalk:(id)sender;
@end
