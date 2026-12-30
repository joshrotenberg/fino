#!/bin/sh
set -eu

case "$*" in
    '-p --output-format stream-json --verbose') provider=claude ;;
    'exec --json -') provider=codex ;;
    *) exit 64 ;;
esac

prompt=$(cat)
case "$provider" in
    claude)
        progress='{"type":"assistant","parent_tool_use_id":null,"message":{"content":[{"type":"text","text":"partial answer"},{"type":"tool_use"}]}}'
        noise='{"type":"assistant","parent_tool_use_id":"fixture-tool","message":{"content":[{"type":"text","text":"ignored subagent"}]}}'
        answer='{"type":"result","subtype":"success","is_error":false,"result":"fixture answer"}'
        done=''
        failure='{"type":"result","subtype":"success","is_error":true,"result":"fixture failure"}'
        ;;
    codex)
        progress='{"type":"item.completed","item":{"id":"item_1","type":"agent_message","text":"partial answer"}}'
        noise='{"type":"item.updated","item":{"id":"item_2","type":"agent_message","text":"ignored update"}}'
        answer='{"type":"item.completed","item":{"id":"item_2","type":"agent_message","text":"fixture answer"}}'
        done='{"type":"turn.completed","usage":{"input_tokens":1,"output_tokens":1,"cached_input_tokens":0}}'
        failure='{"type":"turn.failed","error":{"message":"fixture failure"}}'
        ;;
esac

printf '%s\r\n%s\n' "$progress" "$noise"
case "$prompt" in
    '-fixture
literal "prompt"; $HOME')
        # Exercise concurrent stderr draining and a JSON event larger than a pipe read.
        awk 'BEGIN { for (i = 0; i < 20000; i++) printf "stderr line\n" }' >&2
        awk 'BEGIN { printf "{\"type\":\"fixture.ignored\",\"data\":\""; for(i = 0; i < 100000; i++) printf "x"; print "\"}" }'
        if [ "$provider" = codex ]; then
            printf '%s\n' '{"type":"error","message":"Reconnecting... 1/5 (fixture)"}'
        fi
        printf '%s' "$answer"
        if [ -n "$done" ]; then printf '\n%s' "$done"; fi
        ;;
    provider-failed) printf '%s\n' "$failure" ;;
    child-exit) printf '%s\n%s\n' "$answer" "$done"; exit 7 ;;
    malformed) printf '%s\n' '{"type":' "$answer" "$done" ;;
    missing-completion) ;;
    output-limit) awk 'BEGIN { for(i = 0; i < 1100000; i++) printf "x" }' ;;
    stdout-limit)
        awk 'BEGIN {
            for (i = 0; i < 90; i++) {
                printf "{\"type\":\"fixture.ignored\",\"data\":\""
                for (j = 0; j < 100000; j++) printf "x"
                print "\"}"
            }
        }'
        ;;
    timeout)
        printf '%s\n' "$$" > child.pid
        printf '%s' '{"type":'
        exec /bin/sleep 30
        ;;
    *) exit 65 ;;
esac
