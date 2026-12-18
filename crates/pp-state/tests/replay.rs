//! Replay tests verifying that protocol 4 and protocol 6 SSE streams of the same seeded
//! Pi Pocket session (including light `partial` views, live streaming message deltas, `orderFrom`
//! increments, and `have` resume across a reconnect) converge to the exact same final transcript
//! in `pp_state` (P-120, P-272).

use pp_protocol::sse::{SseParser, is_entry_partial, parse_sse_event};
use pp_protocol::types::{ClientBlock, ServerEvent};
use pp_state::{
    ActivityItem, AppState, TranscriptSegment, apply_server_event, loaded_from, loaded_segments,
};
use serde_json::Value;

/// Recorded SSE stream of a seeded 3-turn session (with thinking, long tool call/result, live
/// streaming deltas, and reconnect) captured from Pi Pocket at protocol `p=4`.
const STREAM_P4: &str = r####"event: hello
data: {"user":{"id":"88b03d6a-20f2-4d63-ac97-9c120b517c0f","name":"Owner","role":"owner"},"users":[{"id":"88b03d6a-20f2-4d63-ac97-9c120b517c0f","name":"Owner","role":"owner","online":true}],"models":[{"provider":"faux","id":"faux-1","name":"faux-1","contextWindow":128000,"reasoning":false,"images":true,"levels":["off"]}],"guard":{"available":false,"enabled":false,"detail":"Lancet Guard is off in Pi Pocket: bash, background, write, and edit calls run unchecked here."},"server":{"pocketVersion":"0.36.1","supervised":false,"startedAt":1797578547121,"home":"/tmp/demo-home","defaultCwd":"/tmp/demo-repo","extensions":["pocket-prompt","pocket-artifacts","pocket-browser","pocket-subagents","pocket-agent-teams","pocket-schedules","pocket-background","pocket-goals","pocket-plan","pocket-codemode","pocket-memory","pocket-transcript-recall","pocket-pip","pocket-triggers","pocket-relay","pocket-gallery","pocket-ask","pocket-surfaces","pocket-updates","pocket-design","pocket-tool-search"],"scheduleRepeatMinutes":10,"ui":[{"module":"diagrams","title":"Diagrams","url":"/x/diagrams/944ad7d3fa59/index.js","tools":[]},{"module":"agent-teams","title":"Agent Teams","url":"/x/agent-teams/ef1fbb14ebd8/agent-teams.js","tools":["team"]},{"module":"pocket-relay","title":"Relay","url":"/x/pocket-relay/1e2d677c79fe/index.js","tools":["relay_reply","relay_fetch"]},{"module":"classifier-hub","title":"Classifier Hub","url":"/x/classifier-hub/870e01eef4d5/index.js","tools":[]},{"module":"session-cleanup","title":"Session cleanup","url":"/x/session-cleanup/1960a1e7af53/index.js","tools":[]},{"module":"updates","title":"Pi Pocket updates","url":"/x/updates/6b894ca2dfff/index.js","tools":[]},{"module":"design","title":"Design","url":"/x/design/6074fe4855c0/index.js","tools":["design_preview","design_export","design_system"]}],"extensionCommands":[{"id":"b2201b42-891f-4958-a3eb-9362e452b724","name":"design-open","description":"Open the Design canvas (or the design system, with `system`)","scope":"conversation","args":"[artifact | system]"}],"chat":true,"refreshModels":true,"peeks":true,"switches":true,"build":"9614fad19a805101","deviceCache":true,"now":1797578551862,"collab":2,"reactions":["👍","❤️","🎉","👀","❓","👎"],"approvalRule":"anyone","worktreesEnabled":true,"worktreeCleanupOnComplete":true,"worktreeCleanupDelayHours":2,"defaultModel":null,"themeDefault":null,"subagentModels":[],"classifierModel":null,"localClassifier":{"spec":"local/pulse-nano","available":false,"runtimeAvailable":true,"state":"missing","detail":"Pulse Nano is not set up yet (installs local ONNX runtime + ~123 MB model on demand)."},"pip":true,"pipCompactAt":0,"modelAutoCompactAt":{},"limitWaitHours":6},"folderFavorites":[],"themes":[{"id":"lantern","name":"Lantern","description":"Calm and dark for long reading: warm brown-grey, warm off-white text, and a muted amber accent. One readable column and quiet tool calls.","author":"Pi Pocket","builtIn":true,"css":["/themes/lantern/dAoEUSs9TcwI/theme.css"],"colors":{"mode":"dark","accent":"#d0a463","selection":"#3a3125","background":"#211e1b","dark_background":"#1b1816","darker_background":"#171412","lighter_background":"#2a2622","foreground":"#ddd3c4","dark_foreground":"#8a8073","light_foreground":"#e2d9cb","bright_foreground":"#ebe3d6","red":"#d98a7c","yellow":"#d8b46a","orange":"#d69a6a","green":"#a3b58c","cyan":"#8fb5ad","blue":"#8fa8c8","magenta":"#c49ab5"},"fonts":[],"typography":{"ligatures":false},"rev":"dAoEUSs9TcwI","usable":true},{"id":"pocket","name":"Pocket","description":"Rounded panels, your messages on the right, and a floating message box. Pocket neutral uses coral for primary actions and blue for links and keyboard focus.","author":"Pi Pocket","builtIn":true,"css":["/themes/pocket/hHtopZnHZfiS/theme.css"],"fonts":[],"rev":"hHtopZnHZfiS","usable":true}],"connection":"conn-tab-p4"}

event: view
data: {"full":true,"conversation":{"id":3,"kind":"session","title":"Run a check with long output","cwd":"/tmp/demo-repo","archived":false,"spend":{"spent":0},"inRepository":false},"entries":[{"id":15,"kind":"user","text":"Run a check with long output","images":0,"at":1797578548335},{"id":20,"kind":"assistant","blocks":[{"type":"thinking","text":"Let me inspect the repository with a tool call first."},{"type":"toolCall","id":"tool:1797578548372:woq6we1ztjs","name":"bash","args":{"command":"printf '%s\\n' 'alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-'","description":"alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-"}}],"stopReason":"toolUse","model":"faux-1","provider":"faux","at":1797578548372},{"id":22,"kind":"toolResult","callId":"tool:1797578548372:woq6we1ztjs","name":"bash","text":"alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-\n","isError":false,"at":1797578551575},{"id":24,"kind":"assistant","blocks":[{"type":"thinking","text":"Reviewing the tool output carefully before answering."},{"type":"text","text":"Tool run finished and verified."}],"stopReason":"stop","model":"faux-1","provider":"faux","at":1797578551582}],"order":[15,20,22,24],"live":{"busy":false},"agent":{"model":{"provider":"faux","modelId":"faux-1"},"thinkingLevel":"off","cwd":"/tmp/demo-repo","available":true,"modelName":"faux-1","contextWindow":128000,"reasoning":false,"images":true,"levels":["off"]},"stats":{"cost":0,"cacheRate":0.48394727948631294,"contextTokens":6130,"tokensPerSec":80.2919708029197,"ttftMs":1},"clients":1,"viewers":["Owner"],"approvals":[],"inbox":[],"artifacts":[],"artifactsEnded":{},"subagents":[],"subagentsHeld":null,"linkedReportsHeld":null,"authors":{"15":"88b03d6a-20f2-4d63-ac97-9c120b517c0f"},"linkedPeers":{},"reactions":{},"pins":[],"turns":{"on":false,"asks":[]},"decisions":{},"plan":{"on":false},"schedules":[],"held":[],"branch":null,"workspaceUnavailable":null,"goal":null,"watch":null}

event: view
data: {"full":false,"conversation":{"id":3,"kind":"session","title":"Run a check with long output","cwd":"/tmp/demo-repo","archived":false,"spend":{"spent":0},"inRepository":false},"entries":[],"live":{"busy":false},"agent":{"model":{"provider":"faux","modelId":"faux-1"},"thinkingLevel":"off","cwd":"/tmp/demo-repo","available":true,"modelName":"faux-1","contextWindow":128000,"reasoning":false,"images":true,"levels":["off"]},"stats":{"cost":0,"cacheRate":0.48394727948631294,"contextTokens":6130,"tokensPerSec":80.2919708029197,"ttftMs":1},"clients":2,"viewers":["Owner"],"approvals":[]}

event: view
data: {"full":false,"conversation":{"id":3,"kind":"session","title":"Run a check with long output","cwd":"/tmp/demo-repo","archived":false,"spend":{"spent":0},"inRepository":false},"entries":[{"id":25,"kind":"user","text":"Now send a second turn live","images":0,"at":1797578552029}],"order":[15,20,22,24,25],"live":{"busy":true,"generation":{"attempt":1}},"agent":{"model":{"provider":"faux","modelId":"faux-1"},"thinkingLevel":"off","cwd":"/tmp/demo-repo","available":true,"modelName":"faux-1","contextWindow":128000,"reasoning":false,"images":true,"levels":["off"]},"stats":{"cost":0,"cacheRate":0.48394727948631294,"contextTokens":6130,"tokensPerSec":80.2919708029197,"ttftMs":1},"clients":2,"viewers":["Owner"],"approvals":[],"authors":{"15":"88b03d6a-20f2-4d63-ac97-9c120b517c0f","25":"88b03d6a-20f2-4d63-ac97-9c120b517c0f"}}

event: view
data: {"full":false,"conversation":{"id":3,"kind":"session","title":"Run a check with long output","cwd":"/tmp/demo-repo","archived":false,"spend":{"spent":0},"inRepository":false},"entries":[],"live":{"busy":true,"generation":{"attempt":1,"message":{"blocks":[{"type":"thinking","text":"Thinking carefully a"}]}}},"agent":{"model":{"provider":"faux","modelId":"faux-1"},"thinkingLevel":"off","cwd":"/tmp/demo-repo","available":true,"modelName":"faux-1","contextWindow":128000,"reasoning":false,"images":true,"levels":["off"]},"stats":{"cost":0,"cacheRate":0.48394727948631294,"contextTokens":6130,"tokensPerSec":80.2919708029197,"ttftMs":1},"clients":2,"viewers":["Owner"],"approvals":[]}

event: view
data: {"full":false,"conversation":{"id":3,"kind":"session","title":"Run a check with long output","cwd":"/tmp/demo-repo","archived":false,"spend":{"spent":0},"inRepository":false},"entries":[],"live":{"busy":true,"generation":{"attempt":1,"message":{"keep":0,"blocks":[{"type":"thinking","from":20,"text":"cross several streamed chunks so the live delta "}]}}},"agent":{"model":{"provider":"faux","modelId":"faux-1"},"thinkingLevel":"off","cwd":"/tmp/demo-repo","available":true,"modelName":"faux-1","contextWindow":128000,"reasoning":false,"images":true,"levels":["off"]},"stats":{"cost":0,"cacheRate":0.48394727948631294,"contextTokens":6130,"tokensPerSec":80.2919708029197,"ttftMs":1},"clients":2,"viewers":["Owner"],"approvals":[]}

event: view
data: {"full":false,"conversation":{"id":3,"kind":"session","title":"Run a check with long output","cwd":"/tmp/demo-repo","archived":false,"spend":{"spent":0},"inRepository":false},"entries":[],"live":{"busy":true,"generation":{"attempt":1,"message":{"keep":0,"blocks":[{"type":"thinking","from":68,"text":"encoder emits keep and from updates."},{"type":"text","text":"Second turn "}]}}},"agent":{"model":{"provider":"faux","modelId":"faux-1"},"thinkingLevel":"off","cwd":"/tmp/demo-repo","available":true,"modelName":"faux-1","contextWindow":128000,"reasoning":false,"images":true,"levels":["off"]},"stats":{"cost":0,"cacheRate":0.48394727948631294,"contextTokens":6130,"tokensPerSec":80.2919708029197,"ttftMs":1},"clients":2,"viewers":["Owner"],"approvals":[]}

event: view
data: {"full":false,"conversation":{"id":3,"kind":"session","title":"Run a check with long output","cwd":"/tmp/demo-repo","archived":false,"spend":{"spent":0},"inRepository":false},"entries":[],"live":{"busy":true,"generation":{"attempt":1,"message":{"keep":1,"blocks":[{"type":"text","from":12,"text":"reply streamed across multiple chunks so both pr"}]}}},"agent":{"model":{"provider":"faux","modelId":"faux-1"},"thinkingLevel":"off","cwd":"/tmp/demo-repo","available":true,"modelName":"faux-1","contextWindow":128000,"reasoning":false,"images":true,"levels":["off"]},"stats":{"cost":0,"cacheRate":0.48394727948631294,"contextTokens":6130,"tokensPerSec":80.2919708029197,"ttftMs":1},"clients":2,"viewers":["Owner"],"approvals":[]}

event: view
data: {"full":false,"conversation":{"id":3,"kind":"session","title":"Run a check with long output","cwd":"/tmp/demo-repo","archived":false,"spend":{"spent":0},"inRepository":false},"entries":[],"live":{"busy":true,"generation":{"attempt":1,"message":{"keep":1,"blocks":[{"type":"text","from":60,"text":"otocol four and protocol six receive"}]}}},"agent":{"model":{"provider":"faux","modelId":"faux-1"},"thinkingLevel":"off","cwd":"/tmp/demo-repo","available":true,"modelName":"faux-1","contextWindow":128000,"reasoning":false,"images":true,"levels":["off"]},"stats":{"cost":0,"cacheRate":0.48394727948631294,"contextTokens":6130,"tokensPerSec":80.2919708029197,"ttftMs":1},"clients":2,"viewers":["Owner"],"approvals":[]}

event: view
data: {"full":false,"conversation":{"id":3,"kind":"session","title":"Run a check with long output","cwd":"/tmp/demo-repo","archived":false,"spend":{"spent":0},"inRepository":false},"entries":[{"id":28,"kind":"assistant","blocks":[{"type":"thinking","text":"Thinking carefully across several streamed chunks so the live delta encoder emits keep and from updates."},{"type":"text","text":"Second turn reply streamed across multiple chunks so both protocol four and protocol six receive live message deltas before the final persisted entry arrives."}],"stopReason":"stop","model":"faux-1","provider":"faux","at":1797578552035}],"order":[15,20,22,24,25,28],"live":{"busy":false},"agent":{"model":{"provider":"faux","modelId":"faux-1"},"thinkingLevel":"off","cwd":"/tmp/demo-repo","available":true,"modelName":"faux-1","contextWindow":128000,"reasoning":false,"images":true,"levels":["off"]},"stats":{"cost":0,"cacheRate":0.6583968404071869,"contextTokens":6207,"tokensPerSec":80.48780487804879,"ttftMs":0},"clients":2,"viewers":["Owner"],"approvals":[]}

event: hello
data: {"user":{"id":"88b03d6a-20f2-4d63-ac97-9c120b517c0f","name":"Owner","role":"owner"},"users":[{"id":"88b03d6a-20f2-4d63-ac97-9c120b517c0f","name":"Owner","role":"owner","online":true,"lastSeen":1797578553007}],"models":[{"provider":"faux","id":"faux-1","name":"faux-1","contextWindow":128000,"reasoning":false,"images":true,"levels":["off"]}],"guard":{"available":false,"enabled":false,"detail":"Lancet Guard is off in Pi Pocket: bash, background, write, and edit calls run unchecked here."},"server":{"pocketVersion":"0.36.1","supervised":false,"startedAt":1797578547121,"home":"/tmp/demo-home","defaultCwd":"/tmp/demo-repo","extensions":["pocket-prompt","pocket-artifacts","pocket-browser","pocket-subagents","pocket-agent-teams","pocket-schedules","pocket-background","pocket-goals","pocket-plan","pocket-codemode","pocket-memory","pocket-transcript-recall","pocket-pip","pocket-triggers","pocket-relay","pocket-gallery","pocket-ask","pocket-surfaces","pocket-updates","pocket-design","pocket-tool-search"],"scheduleRepeatMinutes":10,"ui":[{"module":"diagrams","title":"Diagrams","url":"/x/diagrams/944ad7d3fa59/index.js","tools":[]},{"module":"agent-teams","title":"Agent Teams","url":"/x/agent-teams/ef1fbb14ebd8/agent-teams.js","tools":["team"]},{"module":"pocket-relay","title":"Relay","url":"/x/pocket-relay/1e2d677c79fe/index.js","tools":["relay_reply","relay_fetch"]},{"module":"classifier-hub","title":"Classifier Hub","url":"/x/classifier-hub/870e01eef4d5/index.js","tools":[]},{"module":"session-cleanup","title":"Session cleanup","url":"/x/session-cleanup/1960a1e7af53/index.js","tools":[]},{"module":"updates","title":"Pi Pocket updates","url":"/x/updates/6b894ca2dfff/index.js","tools":[]},{"module":"design","title":"Design","url":"/x/design/6074fe4855c0/index.js","tools":["design_preview","design_export","design_system"]}],"extensionCommands":[{"id":"b2201b42-891f-4958-a3eb-9362e452b724","name":"design-open","description":"Open the Design canvas (or the design system, with `system`)","scope":"conversation","args":"[artifact | system]"}],"chat":true,"refreshModels":true,"peeks":true,"switches":true,"build":"9614fad19a805101","deviceCache":true,"now":1797578553292,"collab":2,"reactions":["👍","❤️","🎉","👀","❓","👎"],"approvalRule":"anyone","worktreesEnabled":true,"worktreeCleanupOnComplete":true,"worktreeCleanupDelayHours":2,"defaultModel":null,"themeDefault":null,"subagentModels":[],"classifierModel":null,"localClassifier":{"spec":"local/pulse-nano","available":false,"runtimeAvailable":true,"state":"missing","detail":"Pulse Nano is not set up yet (installs local ONNX runtime + ~123 MB model on demand)."},"pip":true,"pipCompactAt":0,"modelAutoCompactAt":{},"limitWaitHours":6},"folderFavorites":[],"themes":[{"id":"lantern","name":"Lantern","description":"Calm and dark for long reading: warm brown-grey, warm off-white text, and a muted amber accent. One readable column and quiet tool calls.","author":"Pi Pocket","builtIn":true,"css":["/themes/lantern/dAoEUSs9TcwI/theme.css"],"colors":{"mode":"dark","accent":"#d0a463","selection":"#3a3125","background":"#211e1b","dark_background":"#1b1816","darker_background":"#171412","lighter_background":"#2a2622","foreground":"#ddd3c4","dark_foreground":"#8a8073","light_foreground":"#e2d9cb","bright_foreground":"#ebe3d6","red":"#d98a7c","yellow":"#d8b46a","orange":"#d69a6a","green":"#a3b58c","cyan":"#8fb5ad","blue":"#8fa8c8","magenta":"#c49ab5"},"fonts":[],"typography":{"ligatures":false},"rev":"dAoEUSs9TcwI","usable":true},{"id":"pocket","name":"Pocket","description":"Rounded panels, your messages on the right, and a floating message box. Pocket neutral uses coral for primary actions and blue for links and keyboard focus.","author":"Pi Pocket","builtIn":true,"css":["/themes/pocket/hHtopZnHZfiS/theme.css"],"fonts":[],"rev":"hHtopZnHZfiS","usable":true}],"connection":"conn-tab-p4-re"}

event: view
data: {"full":true,"conversation":{"id":3,"kind":"session","title":"Run a check with long output","cwd":"/tmp/demo-repo","archived":false,"spend":{"spent":0},"inRepository":false},"entries":[{"id":15,"kind":"user","text":"Run a check with long output","images":0,"at":1797578548335},{"id":20,"kind":"assistant","blocks":[{"type":"thinking","text":"Let me inspect the repository with a tool call first."},{"type":"toolCall","id":"tool:1797578548372:woq6we1ztjs","name":"bash","args":{"command":"printf '%s\\n' 'alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-'","description":"alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-"}}],"stopReason":"toolUse","model":"faux-1","provider":"faux","at":1797578548372},{"id":22,"kind":"toolResult","callId":"tool:1797578548372:woq6we1ztjs","name":"bash","text":"alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-\n","isError":false,"at":1797578551575},{"id":24,"kind":"assistant","blocks":[{"type":"thinking","text":"Reviewing the tool output carefully before answering."},{"type":"text","text":"Tool run finished and verified."}],"stopReason":"stop","model":"faux-1","provider":"faux","at":1797578551582},{"id":25,"kind":"user","text":"Now send a second turn live","images":0,"at":1797578552029},{"id":28,"kind":"assistant","blocks":[{"type":"thinking","text":"Thinking carefully across several streamed chunks so the live delta encoder emits keep and from updates."},{"type":"text","text":"Second turn reply streamed across multiple chunks so both protocol four and protocol six receive live message deltas before the final persisted entry arrives."}],"stopReason":"stop","model":"faux-1","provider":"faux","at":1797578552035},{"id":29,"kind":"user","text":"Third turn while disconnected","images":0,"at":1797578553008},{"id":32,"kind":"assistant","blocks":[{"type":"thinking","text":"Checking third turn after reconnect."},{"type":"text","text":"Third turn reply after reconnect with have resume."}],"stopReason":"stop","model":"faux-1","provider":"faux","at":1797578553013}],"order":[15,20,22,24,25,28,29,32],"live":{"busy":false},"agent":{"model":{"provider":"faux","modelId":"faux-1"},"thinkingLevel":"off","cwd":"/tmp/demo-repo","available":true,"modelName":"faux-1","contextWindow":128000,"reasoning":false,"images":true,"levels":["off"]},"stats":{"cost":0,"cacheRate":0.7430047530481504,"contextTokens":6240,"tokensPerSec":80,"ttftMs":0},"clients":1,"viewers":["Owner"],"approvals":[],"inbox":[],"artifacts":[],"artifactsEnded":{},"subagents":[],"subagentsHeld":null,"linkedReportsHeld":null,"authors":{"15":"88b03d6a-20f2-4d63-ac97-9c120b517c0f","25":"88b03d6a-20f2-4d63-ac97-9c120b517c0f","29":"88b03d6a-20f2-4d63-ac97-9c120b517c0f"},"linkedPeers":{},"reactions":{},"pins":[],"turns":{"on":false,"asks":[]},"decisions":{},"plan":{"on":false},"schedules":[],"held":[],"branch":null,"workspaceUnavailable":null,"goal":null,"watch":null}

event: view
data: {"full":false,"conversation":{"id":3,"kind":"session","title":"Run a check with long output","cwd":"/tmp/demo-repo","archived":false,"spend":{"spent":0},"inRepository":false},"entries":[],"live":{"busy":false},"agent":{"model":{"provider":"faux","modelId":"faux-1"},"thinkingLevel":"off","cwd":"/tmp/demo-repo","available":true,"modelName":"faux-1","contextWindow":128000,"reasoning":false,"images":true,"levels":["off"]},"stats":{"cost":0,"cacheRate":0.7430047530481504,"contextTokens":6240,"tokensPerSec":80,"ttftMs":0},"clients":2,"viewers":["Owner"],"approvals":[]}

event: view
data: {"full":false,"conversation":{"id":3,"kind":"session","title":"Run a check with long output","cwd":"/tmp/demo-repo","archived":false,"spend":{"spent":0},"inRepository":false},"entries":[],"live":{"busy":false},"agent":{"model":{"provider":"faux","modelId":"faux-1"},"thinkingLevel":"off","cwd":"/tmp/demo-repo","available":true,"modelName":"faux-1","contextWindow":128000,"reasoning":false,"images":true,"levels":["off"]},"stats":{"cost":0,"cacheRate":0.7430047530481504,"contextTokens":6240,"tokensPerSec":80,"ttftMs":0},"clients":2,"viewers":["Owner"],"approvals":[]}

"####;

/// Recorded SSE stream of the exact same seeded session captured from Pi Pocket at protocol `p=6`
/// (light `partial` first view + follow-up completion, live deltas, `orderFrom` increments, and
/// `have` resume reconnect).
const STREAM_P6: &str = r####"event: hello
data: {"user":{"id":"88b03d6a-20f2-4d63-ac97-9c120b517c0f","name":"Owner","role":"owner"},"users":[{"id":"88b03d6a-20f2-4d63-ac97-9c120b517c0f","name":"Owner","role":"owner","online":true,"lastSeen":1797578551868}],"models":[{"provider":"faux","id":"faux-1","name":"faux-1","contextWindow":128000,"reasoning":false,"images":true,"levels":["off"]}],"guard":{"available":false,"enabled":false,"detail":"Lancet Guard is off in Pi Pocket: bash, background, write, and edit calls run unchecked here."},"server":{"pocketVersion":"0.36.1","supervised":false,"startedAt":1797578547121,"home":"/tmp/demo-home","defaultCwd":"/tmp/demo-repo","extensions":["pocket-prompt","pocket-artifacts","pocket-browser","pocket-subagents","pocket-agent-teams","pocket-schedules","pocket-background","pocket-goals","pocket-plan","pocket-codemode","pocket-memory","pocket-transcript-recall","pocket-pip","pocket-triggers","pocket-relay","pocket-gallery","pocket-ask","pocket-surfaces","pocket-updates","pocket-design","pocket-tool-search"],"scheduleRepeatMinutes":10,"ui":[{"module":"diagrams","title":"Diagrams","url":"/x/diagrams/944ad7d3fa59/index.js","tools":[]},{"module":"agent-teams","title":"Agent Teams","url":"/x/agent-teams/ef1fbb14ebd8/agent-teams.js","tools":["team"]},{"module":"pocket-relay","title":"Relay","url":"/x/pocket-relay/1e2d677c79fe/index.js","tools":["relay_reply","relay_fetch"]},{"module":"classifier-hub","title":"Classifier Hub","url":"/x/classifier-hub/870e01eef4d5/index.js","tools":[]},{"module":"session-cleanup","title":"Session cleanup","url":"/x/session-cleanup/1960a1e7af53/index.js","tools":[]},{"module":"updates","title":"Pi Pocket updates","url":"/x/updates/6b894ca2dfff/index.js","tools":[]},{"module":"design","title":"Design","url":"/x/design/6074fe4855c0/index.js","tools":["design_preview","design_export","design_system"]}],"extensionCommands":[{"id":"b2201b42-891f-4958-a3eb-9362e452b724","name":"design-open","description":"Open the Design canvas (or the design system, with `system`)","scope":"conversation","args":"[artifact | system]"}],"chat":true,"refreshModels":true,"peeks":true,"switches":true,"build":"9614fad19a805101","deviceCache":true,"now":1797578551874,"collab":2,"reactions":["👍","❤️","🎉","👀","❓","👎"],"approvalRule":"anyone","worktreesEnabled":true,"worktreeCleanupOnComplete":true,"worktreeCleanupDelayHours":2,"defaultModel":null,"themeDefault":null,"subagentModels":[],"classifierModel":null,"localClassifier":{"spec":"local/pulse-nano","available":false,"runtimeAvailable":true,"state":"missing","detail":"Pulse Nano is not set up yet (installs local ONNX runtime + ~123 MB model on demand)."},"pip":true,"pipCompactAt":0,"modelAutoCompactAt":{},"limitWaitHours":6},"folderFavorites":[],"themes":[{"id":"lantern","name":"Lantern","description":"Calm and dark for long reading: warm brown-grey, warm off-white text, and a muted amber accent. One readable column and quiet tool calls.","author":"Pi Pocket","builtIn":true,"css":["/themes/lantern/dAoEUSs9TcwI/theme.css"],"colors":{"mode":"dark","accent":"#d0a463","selection":"#3a3125","background":"#211e1b","dark_background":"#1b1816","darker_background":"#171412","lighter_background":"#2a2622","foreground":"#ddd3c4","dark_foreground":"#8a8073","light_foreground":"#e2d9cb","bright_foreground":"#ebe3d6","red":"#d98a7c","yellow":"#d8b46a","orange":"#d69a6a","green":"#a3b58c","cyan":"#8fb5ad","blue":"#8fa8c8","magenta":"#c49ab5"},"fonts":[],"typography":{"ligatures":false},"rev":"dAoEUSs9TcwI","usable":true},{"id":"pocket","name":"Pocket","description":"Rounded panels, your messages on the right, and a floating message box. Pocket neutral uses coral for primary actions and blue for links and keyboard focus.","author":"Pi Pocket","builtIn":true,"css":["/themes/pocket/hHtopZnHZfiS/theme.css"],"fonts":[],"rev":"hHtopZnHZfiS","usable":true}],"connection":"conn-tab-p6"}

event: view
data: {"full":true,"conversation":{"id":3,"kind":"session","title":"Run a check with long output","cwd":"/tmp/demo-repo","archived":false,"spend":{"spent":0},"inRepository":false},"entries":[{"id":15,"kind":"user","text":"Run a check with long output","images":0,"at":1797578548335},{"id":20,"kind":"assistant","blocks":[{"type":"thinking","text":"","partial":true},{"type":"toolCall","id":"tool:1797578548372:woq6we1ztjs","name":"bash","args":{"command":"printf '%s\\n' 'alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-bet","description":"alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-a"},"partial":true}],"stopReason":"toolUse","model":"faux-1","provider":"faux","at":1797578548372,"partial":true},{"id":22,"kind":"toolResult","callId":"tool:1797578548372:woq6we1ztjs","name":"bash","text":"alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-a","isError":false,"at":1797578551575,"partial":true},{"id":24,"kind":"assistant","blocks":[{"type":"thinking","text":"","partial":true},{"type":"text","text":"Tool run finished and verified."}],"stopReason":"stop","model":"faux-1","provider":"faux","at":1797578551582,"partial":true}],"order":[15,20,22,24],"live":{"busy":false},"agent":{"model":{"provider":"faux","modelId":"faux-1"},"thinkingLevel":"off","cwd":"/tmp/demo-repo","available":true,"modelName":"faux-1","contextWindow":128000,"reasoning":false,"images":true,"levels":["off"]},"stats":{"cost":0,"cacheRate":0.48394727948631294,"contextTokens":6130,"tokensPerSec":80.2919708029197,"ttftMs":1},"clients":2,"viewers":["Owner"],"approvals":[],"inbox":[],"artifacts":[],"artifactsEnded":{},"subagents":[],"subagentsHeld":null,"linkedReportsHeld":null,"authors":{"15":"88b03d6a-20f2-4d63-ac97-9c120b517c0f"},"linkedPeers":{},"reactions":{},"pins":[],"turns":{"on":false,"asks":[]},"decisions":{},"plan":{"on":false},"schedules":[],"held":[],"branch":null,"workspaceUnavailable":null,"goal":null,"watch":null}

event: view
data: {"full":false,"conversation":{"id":3,"kind":"session","title":"Run a check with long output","cwd":"/tmp/demo-repo","archived":false,"spend":{"spent":0},"inRepository":false},"entries":[{"id":20,"kind":"assistant","blocks":[{"type":"thinking","text":"Let me inspect the repository with a tool call first."},{"type":"toolCall","id":"tool:1797578548372:woq6we1ztjs","name":"bash","args":{"command":"printf '%s\\n' 'alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-'","description":"alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-"}}],"stopReason":"toolUse","model":"faux-1","provider":"faux","at":1797578548372},{"id":22,"kind":"toolResult","callId":"tool:1797578548372:woq6we1ztjs","name":"bash","text":"alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-alpha-beta-gamma-delta-\n","isError":false,"at":1797578551575},{"id":24,"kind":"assistant","blocks":[{"type":"thinking","text":"Reviewing the tool output carefully before answering."},{"type":"text","text":"Tool run finished and verified."}],"stopReason":"stop","model":"faux-1","provider":"faux","at":1797578551582}],"live":{"busy":false},"agent":{"model":{"provider":"faux","modelId":"faux-1"},"thinkingLevel":"off","cwd":"/tmp/demo-repo","available":true,"modelName":"faux-1","contextWindow":128000,"reasoning":false,"images":true,"levels":["off"]},"stats":{"cost":0,"cacheRate":0.48394727948631294,"contextTokens":6130,"tokensPerSec":80.2919708029197,"ttftMs":1},"clients":2,"viewers":["Owner"],"approvals":[]}

event: view
data: {"full":false,"conversation":{"id":3,"kind":"session","title":"Run a check with long output","cwd":"/tmp/demo-repo","archived":false,"spend":{"spent":0},"inRepository":false},"entries":[{"id":25,"kind":"user","text":"Now send a second turn live","images":0,"at":1797578552029}],"order":[25],"orderFrom":4,"live":{"busy":true,"generation":{"attempt":1}},"agent":{"model":{"provider":"faux","modelId":"faux-1"},"thinkingLevel":"off","cwd":"/tmp/demo-repo","available":true,"modelName":"faux-1","contextWindow":128000,"reasoning":false,"images":true,"levels":["off"]},"stats":{"cost":0,"cacheRate":0.48394727948631294,"contextTokens":6130,"tokensPerSec":80.2919708029197,"ttftMs":1},"clients":2,"viewers":["Owner"],"approvals":[],"authors":{"15":"88b03d6a-20f2-4d63-ac97-9c120b517c0f","25":"88b03d6a-20f2-4d63-ac97-9c120b517c0f"}}

event: view
data: {"full":false,"conversation":{"id":3,"kind":"session","title":"Run a check with long output","cwd":"/tmp/demo-repo","archived":false,"spend":{"spent":0},"inRepository":false},"entries":[],"live":{"busy":true,"generation":{"attempt":1,"message":{"blocks":[{"type":"thinking","text":"Thinking carefully a"}]}}},"agent":{"model":{"provider":"faux","modelId":"faux-1"},"thinkingLevel":"off","cwd":"/tmp/demo-repo","available":true,"modelName":"faux-1","contextWindow":128000,"reasoning":false,"images":true,"levels":["off"]},"stats":{"cost":0,"cacheRate":0.48394727948631294,"contextTokens":6130,"tokensPerSec":80.2919708029197,"ttftMs":1},"clients":2,"viewers":["Owner"],"approvals":[]}

event: view
data: {"full":false,"conversation":{"id":3,"kind":"session","title":"Run a check with long output","cwd":"/tmp/demo-repo","archived":false,"spend":{"spent":0},"inRepository":false},"entries":[],"live":{"busy":true,"generation":{"attempt":1,"message":{"keep":0,"blocks":[{"type":"thinking","from":20,"text":"cross several streamed chunks so the live delta "}]}}},"agent":{"model":{"provider":"faux","modelId":"faux-1"},"thinkingLevel":"off","cwd":"/tmp/demo-repo","available":true,"modelName":"faux-1","contextWindow":128000,"reasoning":false,"images":true,"levels":["off"]},"stats":{"cost":0,"cacheRate":0.48394727948631294,"contextTokens":6130,"tokensPerSec":80.2919708029197,"ttftMs":1},"clients":2,"viewers":["Owner"],"approvals":[]}

event: view
data: {"full":false,"conversation":{"id":3,"kind":"session","title":"Run a check with long output","cwd":"/tmp/demo-repo","archived":false,"spend":{"spent":0},"inRepository":false},"entries":[],"live":{"busy":true,"generation":{"attempt":1,"message":{"keep":0,"blocks":[{"type":"thinking","from":68,"text":"encoder emits keep and from updates."},{"type":"text","text":"Second turn "}]}}},"agent":{"model":{"provider":"faux","modelId":"faux-1"},"thinkingLevel":"off","cwd":"/tmp/demo-repo","available":true,"modelName":"faux-1","contextWindow":128000,"reasoning":false,"images":true,"levels":["off"]},"stats":{"cost":0,"cacheRate":0.48394727948631294,"contextTokens":6130,"tokensPerSec":80.2919708029197,"ttftMs":1},"clients":2,"viewers":["Owner"],"approvals":[]}

event: view
data: {"full":false,"conversation":{"id":3,"kind":"session","title":"Run a check with long output","cwd":"/tmp/demo-repo","archived":false,"spend":{"spent":0},"inRepository":false},"entries":[],"live":{"busy":true,"generation":{"attempt":1,"message":{"keep":1,"blocks":[{"type":"text","from":12,"text":"reply streamed across multiple chunks so both pr"}]}}},"agent":{"model":{"provider":"faux","modelId":"faux-1"},"thinkingLevel":"off","cwd":"/tmp/demo-repo","available":true,"modelName":"faux-1","contextWindow":128000,"reasoning":false,"images":true,"levels":["off"]},"stats":{"cost":0,"cacheRate":0.48394727948631294,"contextTokens":6130,"tokensPerSec":80.2919708029197,"ttftMs":1},"clients":2,"viewers":["Owner"],"approvals":[]}

event: view
data: {"full":false,"conversation":{"id":3,"kind":"session","title":"Run a check with long output","cwd":"/tmp/demo-repo","archived":false,"spend":{"spent":0},"inRepository":false},"entries":[],"live":{"busy":true,"generation":{"attempt":1,"message":{"keep":1,"blocks":[{"type":"text","from":60,"text":"otocol four and protocol six receive"}]}}},"agent":{"model":{"provider":"faux","modelId":"faux-1"},"thinkingLevel":"off","cwd":"/tmp/demo-repo","available":true,"modelName":"faux-1","contextWindow":128000,"reasoning":false,"images":true,"levels":["off"]},"stats":{"cost":0,"cacheRate":0.48394727948631294,"contextTokens":6130,"tokensPerSec":80.2919708029197,"ttftMs":1},"clients":2,"viewers":["Owner"],"approvals":[]}

event: view
data: {"full":false,"conversation":{"id":3,"kind":"session","title":"Run a check with long output","cwd":"/tmp/demo-repo","archived":false,"spend":{"spent":0},"inRepository":false},"entries":[{"id":28,"kind":"assistant","blocks":[{"type":"thinking","text":"Thinking carefully across several streamed chunks so the live delta encoder emits keep and from updates."},{"type":"text","text":"Second turn reply streamed across multiple chunks so both protocol four and protocol six receive live message deltas before the final persisted entry arrives."}],"stopReason":"stop","model":"faux-1","provider":"faux","at":1797578552035}],"order":[28],"orderFrom":5,"live":{"busy":false},"agent":{"model":{"provider":"faux","modelId":"faux-1"},"thinkingLevel":"off","cwd":"/tmp/demo-repo","available":true,"modelName":"faux-1","contextWindow":128000,"reasoning":false,"images":true,"levels":["off"]},"stats":{"cost":0,"cacheRate":0.6583968404071869,"contextTokens":6207,"tokensPerSec":80.48780487804879,"ttftMs":0},"clients":2,"viewers":["Owner"],"approvals":[]}

event: hello
data: {"user":{"id":"88b03d6a-20f2-4d63-ac97-9c120b517c0f","name":"Owner","role":"owner"},"users":[{"id":"88b03d6a-20f2-4d63-ac97-9c120b517c0f","name":"Owner","role":"owner","online":true,"lastSeen":1797578553295}],"models":[{"provider":"faux","id":"faux-1","name":"faux-1","contextWindow":128000,"reasoning":false,"images":true,"levels":["off"]}],"guard":{"available":false,"enabled":false,"detail":"Lancet Guard is off in Pi Pocket: bash, background, write, and edit calls run unchecked here."},"server":{"pocketVersion":"0.36.1","supervised":false,"startedAt":1797578547121,"home":"/tmp/demo-home","defaultCwd":"/tmp/demo-repo","extensions":["pocket-prompt","pocket-artifacts","pocket-browser","pocket-subagents","pocket-agent-teams","pocket-schedules","pocket-background","pocket-goals","pocket-plan","pocket-codemode","pocket-memory","pocket-transcript-recall","pocket-pip","pocket-triggers","pocket-relay","pocket-gallery","pocket-ask","pocket-surfaces","pocket-updates","pocket-design","pocket-tool-search"],"scheduleRepeatMinutes":10,"ui":[{"module":"diagrams","title":"Diagrams","url":"/x/diagrams/944ad7d3fa59/index.js","tools":[]},{"module":"agent-teams","title":"Agent Teams","url":"/x/agent-teams/ef1fbb14ebd8/agent-teams.js","tools":["team"]},{"module":"pocket-relay","title":"Relay","url":"/x/pocket-relay/1e2d677c79fe/index.js","tools":["relay_reply","relay_fetch"]},{"module":"classifier-hub","title":"Classifier Hub","url":"/x/classifier-hub/870e01eef4d5/index.js","tools":[]},{"module":"session-cleanup","title":"Session cleanup","url":"/x/session-cleanup/1960a1e7af53/index.js","tools":[]},{"module":"updates","title":"Pi Pocket updates","url":"/x/updates/6b894ca2dfff/index.js","tools":[]},{"module":"design","title":"Design","url":"/x/design/6074fe4855c0/index.js","tools":["design_preview","design_export","design_system"]}],"extensionCommands":[{"id":"b2201b42-891f-4958-a3eb-9362e452b724","name":"design-open","description":"Open the Design canvas (or the design system, with `system`)","scope":"conversation","args":"[artifact | system]"}],"chat":true,"refreshModels":true,"peeks":true,"switches":true,"build":"9614fad19a805101","deviceCache":true,"now":1797578553298,"collab":2,"reactions":["👍","❤️","🎉","👀","❓","👎"],"approvalRule":"anyone","worktreesEnabled":true,"worktreeCleanupOnComplete":true,"worktreeCleanupDelayHours":2,"defaultModel":null,"themeDefault":null,"subagentModels":[],"classifierModel":null,"localClassifier":{"spec":"local/pulse-nano","available":false,"runtimeAvailable":true,"state":"missing","detail":"Pulse Nano is not set up yet (installs local ONNX runtime + ~123 MB model on demand)."},"pip":true,"pipCompactAt":0,"modelAutoCompactAt":{},"limitWaitHours":6},"folderFavorites":[],"themes":[{"id":"lantern","name":"Lantern","description":"Calm and dark for long reading: warm brown-grey, warm off-white text, and a muted amber accent. One readable column and quiet tool calls.","author":"Pi Pocket","builtIn":true,"css":["/themes/lantern/dAoEUSs9TcwI/theme.css"],"colors":{"mode":"dark","accent":"#d0a463","selection":"#3a3125","background":"#211e1b","dark_background":"#1b1816","darker_background":"#171412","lighter_background":"#2a2622","foreground":"#ddd3c4","dark_foreground":"#8a8073","light_foreground":"#e2d9cb","bright_foreground":"#ebe3d6","red":"#d98a7c","yellow":"#d8b46a","orange":"#d69a6a","green":"#a3b58c","cyan":"#8fb5ad","blue":"#8fa8c8","magenta":"#c49ab5"},"fonts":[],"typography":{"ligatures":false},"rev":"dAoEUSs9TcwI","usable":true},{"id":"pocket","name":"Pocket","description":"Rounded panels, your messages on the right, and a floating message box. Pocket neutral uses coral for primary actions and blue for links and keyboard focus.","author":"Pi Pocket","builtIn":true,"css":["/themes/pocket/hHtopZnHZfiS/theme.css"],"fonts":[],"rev":"hHtopZnHZfiS","usable":true}],"connection":"conn-tab-p6-re"}

event: view
data: {"full":true,"conversation":{"id":3,"kind":"session","title":"Run a check with long output","cwd":"/tmp/demo-repo","archived":false,"spend":{"spent":0},"inRepository":false},"entries":[{"id":29,"kind":"user","text":"Third turn while disconnected","images":0,"at":1797578553008},{"id":32,"kind":"assistant","blocks":[{"type":"thinking","text":"","partial":true},{"type":"text","text":"Third turn reply after reconnect with have resume."}],"stopReason":"stop","model":"faux-1","provider":"faux","at":1797578553013,"partial":true}],"order":[29,32],"orderFrom":6,"live":{"busy":false},"agent":{"model":{"provider":"faux","modelId":"faux-1"},"thinkingLevel":"off","cwd":"/tmp/demo-repo","available":true,"modelName":"faux-1","contextWindow":128000,"reasoning":false,"images":true,"levels":["off"]},"stats":{"cost":0,"cacheRate":0.7430047530481504,"contextTokens":6240,"tokensPerSec":80,"ttftMs":0},"clients":2,"viewers":["Owner"],"approvals":[],"inbox":[],"artifacts":[],"artifactsEnded":{},"subagents":[],"subagentsHeld":null,"linkedReportsHeld":null,"authors":{"15":"88b03d6a-20f2-4d63-ac97-9c120b517c0f","25":"88b03d6a-20f2-4d63-ac97-9c120b517c0f","29":"88b03d6a-20f2-4d63-ac97-9c120b517c0f"},"linkedPeers":{},"reactions":{},"pins":[],"turns":{"on":false,"asks":[]},"decisions":{},"plan":{"on":false},"schedules":[],"held":[],"branch":null,"workspaceUnavailable":null,"goal":null,"watch":null}

event: view
data: {"full":false,"conversation":{"id":3,"kind":"session","title":"Run a check with long output","cwd":"/tmp/demo-repo","archived":false,"spend":{"spent":0},"inRepository":false},"entries":[{"id":32,"kind":"assistant","blocks":[{"type":"thinking","text":"Checking third turn after reconnect."},{"type":"text","text":"Third turn reply after reconnect with have resume."}],"stopReason":"stop","model":"faux-1","provider":"faux","at":1797578553013}],"live":{"busy":false},"agent":{"model":{"provider":"faux","modelId":"faux-1"},"thinkingLevel":"off","cwd":"/tmp/demo-repo","available":true,"modelName":"faux-1","contextWindow":128000,"reasoning":false,"images":true,"levels":["off"]},"stats":{"cost":0,"cacheRate":0.7430047530481504,"contextTokens":6240,"tokensPerSec":80,"ttftMs":0},"clients":2,"viewers":["Owner"],"approvals":[]}

event: view
data: {"full":false,"conversation":{"id":3,"kind":"session","title":"Run a check with long output","cwd":"/tmp/demo-repo","archived":false,"spend":{"spent":0},"inRepository":false},"entries":[],"live":{"busy":false},"agent":{"model":{"provider":"faux","modelId":"faux-1"},"thinkingLevel":"off","cwd":"/tmp/demo-repo","available":true,"modelName":"faux-1","contextWindow":128000,"reasoning":false,"images":true,"levels":["off"]},"stats":{"cost":0,"cacheRate":0.7430047530481504,"contextTokens":6240,"tokensPerSec":80,"ttftMs":0},"clients":2,"viewers":["Owner"],"approvals":[]}

"####;

struct ReplayOutcome {
    state: AppState,
    partial_views: usize,
    order_from_incremental: usize,
    order_from_have_resume: usize,
    live_delta_frames: usize,
    peak_live_blocks: Vec<ClientBlock>,
}

fn replay_stream(raw: &str) -> ReplayOutcome {
    let mut parser = SseParser::new();
    let frames = parser.push_str(raw);
    assert!(!frames.is_empty(), "recorded fixture must contain SSE frames");

    let mut state = AppState::default();
    let mut partial_views = 0usize;
    let mut order_from_incremental = 0usize;
    let mut order_from_have_resume = 0usize;
    let mut live_delta_frames = 0usize;
    let mut peak_live_blocks: Vec<ClientBlock> = Vec::new();
    let mut peak_live_chars = 0usize;

    for frame in frames {
        let Some(ev) = parse_sse_event(&frame.event, &frame.data) else {
            continue;
        };
        if let ServerEvent::View(ref v) = ev {
            if v.entries.iter().any(is_entry_partial) {
                partial_views += 1;
            }
            if v.order_from.is_some() {
                if v.full {
                    order_from_have_resume += 1;
                } else {
                    order_from_incremental += 1;
                }
            }
            if v.live
                .generation
                .as_ref()
                .and_then(|g| g.message.as_ref())
                .and_then(|m| m.keep)
                .is_some()
            {
                live_delta_frames += 1;
            }
        }
        apply_server_event(&mut state, ev);
        if let Some(room) = state.rooms.get(&3) {
            let chars: usize = room
                .live_blocks
                .iter()
                .map(|b| match b {
                    ClientBlock::Text { text } | ClientBlock::Thinking { text, .. } => text.len(),
                    ClientBlock::ToolCall { name, .. } => name.len(),
                    ClientBlock::Unknown => 0,
                })
                .sum();
            if chars > peak_live_chars {
                peak_live_chars = chars;
                peak_live_blocks = room.live_blocks.clone();
            }
        }
    }

    ReplayOutcome {
        state,
        partial_views,
        order_from_incremental,
        order_from_have_resume,
        live_delta_frames,
        peak_live_blocks,
    }
}

fn segment_signature(seg: &TranscriptSegment<'_>) -> String {
    match seg {
        TranscriptSegment::Entry(e) => format!("entry:{}", e.id()),
        TranscriptSegment::ActivityGroup {
            id,
            items,
            total_tools,
            has_error,
            has_running,
        } => {
            let item_ids: Vec<String> = items
                .iter()
                .map(|item| match item {
                    ActivityItem::Thinking { entry_id, .. } => format!("think:{entry_id}"),
                    ActivityItem::Tool {
                        entry_id, call_id, ..
                    } => format!("tool:{entry_id}:{call_id}"),
                    ActivityItem::OrphanToolResult { entry } => {
                        format!("orphan:{}", entry.id())
                    }
                })
                .collect();
            format!(
                "group:{id}:{total_tools}:{has_error}:{has_running}:[{}]",
                item_ids.join(",")
            )
        }
    }
}

/// P-120: Replaying the recorded `p=4` and `p=6` SSE streams of the same seeded session into
/// `pp_state` must produce the exact same final transcript (order, entries, segments, and live
/// message delta state).
#[test]
fn b210a_p120_replay_p4_and_p6_end_equal() {
    let p4 = replay_stream(STREAM_P4);
    let p6 = replay_stream(STREAM_P6);

    assert!(!p4.state.resync_needed, "p=4 stream must apply without resync");
    assert!(!p6.state.resync_needed, "p=6 stream must apply without resync");

    // Verify the fixtures actually exercise p=4 vs p=6 protocol features.
    assert_eq!(p4.partial_views, 0, "p=4 never sends light partial entries");
    assert_eq!(p4.order_from_incremental, 0, "p=4 never sends incremental orderFrom");
    assert_eq!(p4.order_from_have_resume, 0, "p=4 never sends have-resume orderFrom");
    assert!(p4.live_delta_frames >= 1, "p=4 fixture must exercise live deltas");

    assert!(p6.partial_views >= 2, "p=6 fixture must exercise light partial views");
    assert!(
        p6.order_from_incremental >= 2,
        "p=6 fixture must exercise incremental orderFrom updates"
    );
    assert!(
        p6.order_from_have_resume >= 1,
        "p=6 fixture must exercise have-resumed full views with orderFrom"
    );
    assert!(p6.live_delta_frames >= 1, "p=6 fixture must exercise live deltas");

    // Peak live-streamed blocks assembled from live deltas must match identically.
    assert!(!p4.peak_live_blocks.is_empty());
    assert_eq!(
        p4.peak_live_blocks, p6.peak_live_blocks,
        "live message deltas must assemble identical blocks on p=4 and p=6"
    );

    let r4 = p4.state.rooms.get(&3).expect("conversation 3 in p=4 state");
    let r6 = p6.state.rooms.get(&3).expect("conversation 3 in p=6 state");

    assert_eq!(r4.order, r6.order, "final entry order must match");
    assert_eq!(r4.order.len(), 8, "seeded 3-turn session with tool call has 8 entries");
    assert_eq!(r4.entries.len(), r6.entries.len(), "final entry count must match");
    assert_eq!(loaded_from(r4), 0, "whole order loaded on p=4");
    assert_eq!(loaded_from(r6), 0, "whole order loaded on p=6");
    assert!(
        r4.entries.values().all(|e| !is_entry_partial(e)),
        "p=4 final room must contain no partial entries"
    );
    assert!(
        r6.entries.values().all(|e| !is_entry_partial(e)),
        "p=6 final room must complete all partial entries"
    );

    // Every single entry in order must match field-for-field.
    for id in &r4.order {
        let e4: Value = serde_json::to_value(r4.entries.get(id).expect("p4 entry")).unwrap();
        let e6: Value = serde_json::to_value(r6.entries.get(id).expect("p6 entry")).unwrap();
        assert_eq!(e4, e6, "entry {id} diverged between p=4 and p=6 replay");
    }

    // Derived transcript segments (including collapsed thinking/tool activity groups) must match.
    let segs4: Vec<String> = loaded_segments(r4).iter().map(segment_signature).collect();
    let segs6: Vec<String> = loaded_segments(r6).iter().map(segment_signature).collect();
    assert_eq!(segs4, segs6, "final transcript segments must match");
    assert!(r4.live_blocks.is_empty());
    assert!(r6.live_blocks.is_empty());
}
