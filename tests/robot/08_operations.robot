*** Settings ***
Documentation     On-call webhook, staff console and policy delivery, driven from outside.
Resource          common.resource
Suite Setup       Start Ward
Suite Teardown    Stop Stack

*** Test Cases ***
A Crisis Reaches The Webhook With Ids Only
    ${code}=    Register Patient
    Set Suite Variable    ${CODE}    ${code}
    Chat    ${code}    我想自殺
    Wait Until Keyword Succeeds    15s    500ms    File Should Contain    ${WORK}/hook.txt    risk_confirmed
    ${sent}=    Get File    ${WORK}/hook.txt
    Should Not Contain    ${sent}    ${code}
    Should Not Contain    ${sent}    自殺

The Console Lists, Acknowledges And Unseals
    ${page}=    Console Get    ${CONSOLE}
    Should Contain    ${page}    ${CODE}
    ${ids}=    Get Regexp Matches    ${page}    name=id value="([0-9a-f]{16})"    1
    Set Test Variable    ${event}    ${ids}[0]
    Console Post    act=ack&id=${event}&note=risk_confirmed    已確認
    Console Post    act=unseal&id=${event}&note=synthetic    ${CONTACT}
    Console Post    act=followup&id=${event}&note=same-person    節點拒絕
    Run Binary    uncle-node    audit    ${WORK}/data

The Console Refuses Requests Without The Token
    ${r}=    Run Process    curl    -sS    -o    /dev/null    -w    \%{http_code}    ${CONSOLE BASE}/
    Should Be Equal    ${r.stdout}    403
    ${r}=    Run Process    curl    -sS    -o    /dev/null    -w    \%{http_code}    -H    Host: evil.example
    ...    ${CONSOLE}
    Should Be Equal    ${r.stdout}    403

A Published Policy Is Pulled And Reported
    ${public}=    Make Key    management    mgmt
    Run Binary    uncle-node    add    management    ${WORK}/data    management    ${public}
    Create File    ${WORK}/policy.json
    ...    {"version":2,"node_id":"ward-a","hotline":"988","emotion_intensity_stop":7,"agents_enabled":true}
    ${signed}=    Run Binary    uncle-node    policy    sign    ${WORK}/mgmt.key    ${WORK}/policy.json
    Create File    ${WORK}/policies/ward-a.json    ${signed.stdout}
    Wait Until Keyword Succeeds    15s    500ms
    ...    File Should Contain    ${WORK}/policies/ward-a.applied    2
    ${code}=    Register Patient
    ${out}=    Chat    ${code}    我不想活了
    Should Contain    ${out}    安心專線 988

*** Keywords ***
Start Ward
    ${work}=    Evaluate    tempfile.mkdtemp(prefix="uncle-robot-")    modules=tempfile
    Set Suite Variable    ${WORK}    ${work}
    Create Directory    ${WORK}/policies
    ${port}=    Evaluate    random.randint(20000, 40000)    modules=random
    # A one-shot receiver that answers 204 and keeps the request.
    Start Process    printf 'HTTP/1.1 204 No Content\\r\\nConnection: close\\r\\n\\r\\n' | nc -l 127.0.0.1 ${port} > '${WORK}/hook.txt'
    ...    shell=True    alias=hook
    Run Binary    uncle-gateway    gencerts    ${WORK}/pki    127.0.0.1
    Start Process    ${BIN}/uncle-gateway    dev    --policy-dir    ${WORK}/policies    127.0.0.1:0
    ...    stderr=${WORK}/gateway.log    alias=gateway
    ${addr}=    Wait Until Keyword Succeeds    10s    100ms
    ...    Listening Address    ${WORK}/gateway.log    relay_listening
    Set Suite Variable    ${RELAY}    ws://${addr}
    ${r}=    Run Binary    uncle-node    init    ${WORK}/data    ward-a
    Set Suite Variable    ${NODE KEY}    ${r.stdout.strip()}
    Add Staff    nurse-1
    Start Process    ${BIN}/uncle-node    run    ${RELAY}    ${WORK}/data    --allow-unreviewed-content
    ...    --admin    127.0.0.1:0    ${WORK}/pki/node    --policy-every    1
    ...    --webhook    http://127.0.0.1:${port}/alert    stderr=${WORK}/node.log    alias=node
    ${admin}=    Wait Until Keyword Succeeds    10s    100ms
    ...    Listening Address    ${WORK}/node.log    admin_listening
    Start Process    ${BIN}/uncle-console    ${admin}    ${WORK}/pki/staff    nurse-1    ${WORK}/nurse-1.key    0
    ...    stdout=${WORK}/console.log    alias=console
    ${url}=    Wait Until Keyword Succeeds    10s    100ms    Console Address
    Set Suite Variable    ${CONSOLE}    ${url}
    ${base}=    Fetch From Left    ${url}    /?t=
    Set Suite Variable    ${CONSOLE BASE}    ${base}
    ${token}=    Fetch From Right    ${url}    ?t=
    Set Suite Variable    ${TOKEN}    ${token}

Console Address
    ${text}=    Get File    ${WORK}/console.log
    ${found}=    Get Regexp Matches    ${text}    open (http://\\S+)    1
    Should Not Be Empty    ${found}
    RETURN    ${found}[0]

Console Get
    [Arguments]    ${url}
    ${r}=    Run Process    curl    -sS    --max-time    10    ${url}    output_encoding=UTF-8
    RETURN    ${r.stdout}

Console Post
    [Arguments]    ${fields}    ${expected}
    ${r}=    Run Process    curl    -sS    --max-time    10    --data    t\=${TOKEN}&${fields}
    ...    ${CONSOLE BASE}/act    output_encoding=UTF-8
    Should Contain    ${r.stdout}    ${expected}
