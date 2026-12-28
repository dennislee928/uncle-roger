*** Settings ***
Documentation     Phase 2: mutual TLS, request filtering and revocation, seen from outside with curl.
Resource          common.resource
Suite Setup       Start TLS Stack
Suite Teardown    Stop Stack

*** Test Cases ***
A Patient Can Register And Talk Over Mutual TLS
    ${r}=    Run Binary    uncle-client    wss://${PATIENT}    ward-a    ${NODE KEY}    register
    ...    --tls    ${WORK}/pki/device    --stdin-secrets
    ...    stdin=同意\n${PASS}\n${PASS}\n${LAST3}\n${CONTACT}\n
    Should Contain    ${r.stdout}    你的代號

Without A Device Certificate Nothing Gets In
    Curl Is Refused    https://${PATIENT}/v1/patient/ward-a    --cacert    ${WORK}/pki/device/ca.pem

A Patient Certificate Cannot Use The Node Port
    Curl Is Refused    https://${NODES}/v1/node/ward-a    --cacert    ${WORK}/pki/device/ca.pem
    ...    --cert    ${WORK}/pki/device/device.pem    --key    ${WORK}/pki/device/device.key

A Revoked Certificate Is Refused After Restart
    @{device}=    Create List    --cacert    ${WORK}/pki/device/ca.pem
    ...    --cert    ${WORK}/pki/device/device.pem    --key    ${WORK}/pki/device/device.key
    # Control: the same certificate is let through by the gateway without a deny list.
    ${before}=    Upgrade With Curl    https://${PATIENT}/v1/patient/ward-a    @{device}
    Should Contain    ${before.stdout}    101 Switching
    ${r}=    Run Binary    uncle-gateway    fingerprint    ${WORK}/pki/device/device.pem
    Create File    ${WORK}/deny.txt    ${r.stdout}
    Start Process    ${BIN}/uncle-gateway    run    ${WORK}/pki/server    --deny    ${WORK}/deny.txt
    ...    127.0.0.1:0    127.0.0.1:0    stderr=${WORK}/gateway2.log    alias=revoking
    ${addr}=    Wait Until Keyword Succeeds    10s    100ms
    ...    Listening Address    ${WORK}/gateway2.log    listening Patient
    Curl Is Refused    https://${addr}/v1/patient/ward-a    @{device}

Plain TCP Is Refused Outside Loopback
    ${r}=    Run Binary    uncle-gateway    dev    0.0.0.0:0    rc=fail
    Should Contain    ${r.stderr}    loopback

*** Keywords ***
Start TLS Stack
    ${work}=    Evaluate    tempfile.mkdtemp(prefix="uncle-robot-")    modules=tempfile
    Set Suite Variable    ${WORK}    ${work}
    Run Binary    uncle-gateway    gencerts    ${WORK}/pki    127.0.0.1
    Start Process    ${BIN}/uncle-gateway    run    ${WORK}/pki/server    127.0.0.1:0    127.0.0.1:0
    ...    stderr=${WORK}/gateway.log    alias=gateway
    ${patient}=    Wait Until Keyword Succeeds    10s    100ms
    ...    Listening Address    ${WORK}/gateway.log    listening Patient
    ${nodes}=    Wait Until Keyword Succeeds    10s    100ms
    ...    Listening Address    ${WORK}/gateway.log    listening Node
    Set Suite Variable    ${PATIENT}    ${patient}
    Set Suite Variable    ${NODES}    ${nodes}
    ${r}=    Run Binary    uncle-node    init    ${WORK}/data    ward-a
    Set Suite Variable    ${NODE KEY}    ${r.stdout.strip()}
    Start Process    ${BIN}/uncle-node    run    wss://${NODES}    ${WORK}/data    --tls    ${WORK}/pki/node
    ...    --allow-unreviewed-content    stderr=${WORK}/node.log    alias=node
    Sleep    500ms

Upgrade With Curl
    [Arguments]    ${url}    @{tls}
    ${r}=    Run Process    curl    -sS    --max-time    3    --http1.1    @{tls}
    ...    -H    Connection: Upgrade    -H    Upgrade: websocket    -H    Sec-WebSocket-Version: 13
    ...    -H    Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ\=\=    -i    ${url}
    RETURN    ${r}

Curl Is Refused
    [Arguments]    ${url}    @{tls}
    ${r}=    Upgrade With Curl    ${url}    @{tls}
    Should Not Contain    ${r.stdout}    101 Switching
    Should Not Be Equal As Integers    ${r.rc}    0
