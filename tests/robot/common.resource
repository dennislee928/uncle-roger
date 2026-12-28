*** Settings ***
Library    OperatingSystem
Library    Process
Library    String

*** Variables ***
${PASS}       SYNTHETIC-今天下雪了想喝茶
${LAST3}      678
${CONTACT}    SYNTHETIC-CONTACT-0900-000-678

*** Keywords ***
Run Binary
    [Documentation]    Run one of the built binaries; fail unless it exits with the expected code.
    [Arguments]    ${name}    @{args}    ${rc}=0    ${stdin}=${NONE}
    ${r}=    Run Process    ${BIN}/${name}    @{args}    stdin=${stdin}    timeout=60s    on_timeout=kill
    ...    output_encoding=UTF-8
    IF    '${rc}' == 'fail'
        Should Not Be Equal As Integers    ${r.rc}    0    ${name} should have failed: ${r.stdout}
    ELSE
        Should Be Equal As Integers    ${r.rc}    ${rc}    ${name} failed: ${r.stderr}
    END
    RETURN    ${r}

Listening Address
    [Arguments]    ${log}    ${pattern}
    ${text}=    Get File    ${log}
    ${found}=    Get Regexp Matches    ${text}    ${pattern} (127\\.0\\.0\\.1:\\d+)    1
    Should Not Be Empty    ${found}
    RETURN    ${found}[0]

Start Stack
    [Documentation]    A plain loopback relay and one ward node with fresh data.
    ${work}=    Evaluate    tempfile.mkdtemp(prefix="uncle-robot-")    modules=tempfile
    Set Suite Variable    ${WORK}    ${work}
    Start Process    ${BIN}/uncle-gateway    dev    127.0.0.1:0    stderr=${WORK}/gateway.log
    ...    alias=gateway
    ${addr}=    Wait Until Keyword Succeeds    10s    100ms
    ...    Listening Address    ${WORK}/gateway.log    relay_listening
    Set Suite Variable    ${RELAY}    ws://${addr}
    ${r}=    Run Binary    uncle-node    init    ${WORK}/data    ward-a
    Set Suite Variable    ${NODE KEY}    ${r.stdout.strip()}
    Start Node

Start Node
    Start Process    ${BIN}/uncle-node    run    ${RELAY}    ${WORK}/data    --allow-unreviewed-content
    ...    stderr=${WORK}/node.log    alias=node
    Sleep    500ms

Stop Stack
    Terminate All Processes    kill=True
    Remove Directory    ${WORK}    recursive=True

Register Patient
    [Arguments]    ${passphrase}=${PASS}
    ${r}=    Run Binary    uncle-client    ${RELAY}    ward-a    ${NODE KEY}    register    --stdin-secrets
    ...    stdin=同意\n${passphrase}\n${passphrase}\n${LAST3}\n${CONTACT}\n
    ${code}=    Get Regexp Matches    ${r.stdout}    代號：([0-9a-f]{16})    1
    Sleep    200ms
    RETURN    ${code}[0]

Chat
    [Documentation]    Log in and send each line in turn. Returns everything printed.
    [Arguments]    ${code}    @{lines}    ${passphrase}=${PASS}    ${rc}=0
    ${script}=    Catenate    SEPARATOR=\n    ${passphrase}    ${LAST3}    @{lines}    ${EMPTY}
    ${r}=    Run Binary    uncle-client    ${RELAY}    ward-a    ${NODE KEY}    ${code}    --stdin-secrets
    ...    stdin=${script}    rc=${rc}
    Sleep    200ms
    RETURN    ${r.stdout}

Make Key
    [Arguments]    ${kind}    ${name}
    ${r}=    Run Binary    uncle-node    keygen    ${kind}    ${WORK}/${name}.key
    RETURN    ${r.stdout.strip()}

Add Staff
    [Arguments]    ${name}
    ${public}=    Make Key    staff    ${name}
    Run Binary    uncle-node    add    staff    ${WORK}/data    ${name}    ${public}

Staff List
    ${r}=    Run Binary    uncle-node    staff    list    ${WORK}/data
    RETURN    ${r.stdout}

First Id
    [Arguments]    ${text}    ${label}
    ${ids}=    Get Regexp Matches    ${text}    ${label} ([0-9a-f]{16})    1
    Should Not Be Empty    ${ids}    no ${label} in: ${text}
    RETURN    ${ids}[-1]

Data Must Not Contain
    [Arguments]    ${secret}
    ${r}=    Run Process    grep    -r    -a    -F    --    ${secret}    ${WORK}/data
    Should Be Equal As Integers    ${r.rc}    1    found "${secret}" in node storage

File Should Contain
    [Arguments]    ${path}    ${expected}
    ${text}=    Get File    ${path}
    Should Contain    ${text}    ${expected}
