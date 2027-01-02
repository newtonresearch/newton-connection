/*
	File:		NCAppleTalk.mm

	Contains:	Runs the helper that lets a Newton dock over AppleTalk.
*/

#import "NCAppleTalk.h"
#import "PreferenceKeys.h"
#include <signal.h>
#include <errno.h>

#define kHelperName		@"dock-appletalk"
#define kStartTimeout	30.0		// seconds
#define kDefaultPort		3679		// as in EthernetEndpoint.h

typedef NS_ENUM(NSInteger, NCAppleTalkState) { kOff, kStarting, kRunning };


@interface NCAppleTalk ()
{
	NCAppleTalkState state;
	pid_t helperPid;
	NSString * interfaces;
	NSString * problem;
	NSURL * logFile;
	NSTimer * timer;
	NSDate * startTime;
}
@end


@implementation NCAppleTalk

+ (NCAppleTalk *)shared {
	static NCAppleTalk * instance = nil;
	static dispatch_once_t once;
	dispatch_once(&once, ^{ instance = [[NCAppleTalk alloc] init]; });
	return instance;
}

- (NSString *)helperPath {
	return [NSBundle.mainBundle pathForAuxiliaryExecutable:kHelperName];
}

- (BOOL)isAvailable {
	return self.helperPath != nil;
}

- (BOOL)isOn {
	return state != kOff;
}

- (BOOL)isStarting {
	return state == kStarting;
}

- (NSString *)status {
	if (!self.isAvailable)
		return @"This copy of Newton Connection was built without AppleTalk.";
	switch (state) {
	case kStarting:
		return @"Starting…";
	case kRunning:
		return [NSString stringWithFormat:@"On, using %@.", interfaces];
	default:
		return problem ? [NSString stringWithFormat:@"Not running: %@", problem] : @"Off.";
	}
}

- (void)setState:(NCAppleTalkState)inState {
	state = inState;
	[NSNotificationCenter.defaultCenter postNotificationName:kAppleTalkDidChangeNotification object:self];
}


/* -----------------------------------------------------------------------------
	Start the helper.
	It needs /dev/bpf*, which normally only root can open. It gives up root's
	rights as soon as it has.
----------------------------------------------------------------------------- */

static NSString * ShellQuoted(NSString * inStr) {
	return [NSString stringWithFormat:@"'%@'", [inStr stringByReplacingOccurrencesOfString:@"'" withString:@"'\\''"]];
}

- (void)start {
	NSString * helper = self.helperPath;
	if (state != kOff || helper == nil)
		return;

	NSFileManager * fm = NSFileManager.defaultManager;
	NSURL * library = [fm URLForDirectory:NSLibraryDirectory inDomain:NSUserDomainMask appropriateForURL:nil create:YES error:NULL];
	NSURL * folder = [library URLByAppendingPathComponent:@"Logs/Newton Connection" isDirectory:YES];
	[fm createDirectoryAtURL:folder withIntermediateDirectories:YES attributes:nil error:NULL];
	logFile = [folder URLByAppendingPathComponent:@"AppleTalk.log"];
	[self setAsideLog];

	NSInteger port = [NSUserDefaults.standardUserDefaults integerForKey:kTCPIPPortPref];
	if (port == 0)
		port = kDefaultPort;
	NSArray<NSString *> * args = @[
		@"--target", [NSString stringWithFormat:@"127.0.0.1:%ld", (long)port],
		@"--run-as", [NSString stringWithFormat:@"%u:%u", getuid(), getgid()],
		@"--quit-with", [NSString stringWithFormat:@"%d", getpid()],
		@"--log", logFile.path
	];

	interfaces = nil;
	problem = nil;
	helperPid = 0;
	startTime = nil;
	[self setState:kStarting];

	if (access("/dev/bpf0", R_OK | W_OK) == 0) {
		// something like Wireshark's ChmodBPF has given us access
		NSTask * task = [[NSTask alloc] init];
		task.launchPath = helper;
		task.arguments = args;
		@try {
			[task launch];
		} @catch (NSException * exception) {
			[self failed:exception.reason];
			return;
		}
	} else {
		NSMutableArray * words = [NSMutableArray arrayWithObject:ShellQuoted(helper)];
		for (NSString * arg in args)
			[words addObject:ShellQuoted(arg)];
		NSString * command = [[words componentsJoinedByString:@" "] stringByAppendingString:@" </dev/null >/dev/null 2>&1 &"];
		command = [command stringByReplacingOccurrencesOfString:@"\\" withString:@"\\\\"];
		command = [command stringByReplacingOccurrencesOfString:@"\"" withString:@"\\\""];
		NSString * source = [NSString stringWithFormat:
			@"do shell script \"%@\" with prompt \"Newton Connection needs access to the network hardware to use AppleTalk.\" with administrator privileges", command];
		NSDictionary * error = nil;
		[[[NSAppleScript alloc] initWithSource:source] executeAndReturnError:&error];
		if (error) {
			BOOL isCancelled = [error[NSAppleScriptErrorNumber] intValue] == userCanceledErr;
			if (isCancelled) {
				[NSUserDefaults.standardUserDefaults setBool:NO forKey:kAppleTalkPref];
				[self stop];
			} else
				[self failed:error[NSAppleScriptErrorMessage]];
			return;
		}
	}

	startTime = [NSDate date];
	[self checkEvery:0.25];
}

- (void)checkEvery:(NSTimeInterval)inInterval {
	[timer invalidate];
	timer = [NSTimer timerWithTimeInterval:inInterval target:self selector:@selector(check:) userInfo:nil repeats:YES];
	// also while a menu is open
	[NSRunLoop.mainRunLoop addTimer:timer forMode:NSRunLoopCommonModes];
}


/* -----------------------------------------------------------------------------
	While starting, wait for the helper to report how it went. Its line is
		ready <pid> <wifi|wired> <interfaces> <name>		or		error <message>
	separated by tabs. Afterwards, notice if the helper quits.
----------------------------------------------------------------------------- */

- (void)check:(NSTimer *)inTimer {
	if (state == kRunning) {
		if (kill(helperPid, 0) != 0)
			[self failed:[NSString stringWithFormat:@"It stopped unexpectedly. See %@", [[logFile URLByDeletingPathExtension] URLByAppendingPathExtension:@"previous.log"].path.stringByAbbreviatingWithTildeInPath]];
		return;
	}

	NSString * log = [NSString stringWithContentsOfURL:logFile encoding:NSUTF8StringEncoding error:NULL];
	// only whole lines
	NSArray<NSString *> * lines = [log componentsSeparatedByString:@"\n"];
	for (NSUInteger i = 0; i + 1 < lines.count; ++i) {
		NSArray<NSString *> * fields = [lines[i] componentsSeparatedByString:@"\t"];
		if ([fields[0] isEqualToString:@"error"] && fields.count >= 2) {
			[self failed:fields[1]];
			return;
		}
		if ([fields[0] isEqualToString:@"ready"] && fields.count >= 5) {
			helperPid = fields[1].intValue;
			if (helperPid <= 1)
				continue;
			interfaces = fields[3];
			[self setState:kRunning];
			[self checkEvery:2.0];
			if ([fields[2] isEqualToString:@"wired"])
				[self warnNoWiFi];
			return;
		}
	}
	if (-startTime.timeIntervalSinceNow > kStartTimeout)
		[self failed:@"It did not start."];
}


- (void)setAsideLog {
	NSFileManager * fm = NSFileManager.defaultManager;
	NSURL * previous = [[logFile URLByDeletingPathExtension] URLByAppendingPathExtension:@"previous.log"];
	[fm removeItemAtURL:previous error:NULL];
	[fm moveItemAtURL:logFile toURL:previous error:NULL];
}


/* -----------------------------------------------------------------------------
	Stop the helper. It is running as us, so we may.
----------------------------------------------------------------------------- */

- (void)stop {
	[timer invalidate];
	timer = nil;
	if (state == kRunning && helperPid > 1) {
		pid_t pid = helperPid;
		if (kill(pid, SIGTERM) != 0)
			NSLog(@"can't stop the AppleTalk helper %d: %s", pid, strerror(errno));
		// if that is not enough
		dispatch_after(dispatch_time(DISPATCH_TIME_NOW, 2 * NSEC_PER_SEC), dispatch_get_main_queue(), ^{
			if (kill(pid, 0) == 0) {
				NSLog(@"the AppleTalk helper %d did not stop, killing it", pid);
				kill(pid, SIGKILL);
			}
		});
	}
	// it also quits when its log is gone, even if we never learned its process number
	if (state != kOff && logFile)
		[self setAsideLog];
	helperPid = 0;
	problem = nil;
	[self setState:kOff];
}


#pragma mark Alerts

- (void)failed:(NSString *)inReason {
	[self stop];
	problem = inReason ?: @"unknown error";
	[self setState:kOff];
	[self alert:@"AppleTalk is not available." info:problem];
}

- (void)warnNoWiFi {
	[self alert:@"A Newton on Wi-Fi can’t connect yet."
			 info:@"To connect, this Mac has to be on the same Wi-Fi network as the Newton. Join that network, then turn AppleTalk off and on again in Preferences.\n\nYou can leave Ethernet connected: it makes transfers much faster."];
}

- (void)alert:(NSString *)inMessage info:(NSString *)inInfo {
	// not from within the timer: the alert runs until it is dismissed
	dispatch_async(dispatch_get_main_queue(), ^{
		NSAlert * alert = [[NSAlert alloc] init];
		alert.messageText = inMessage;
		alert.informativeText = inInfo;
		[alert runModal];
	});
}

@end
