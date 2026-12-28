*** Settings ***
Documentation     Phase 1 and 3: verified node, passphrase login, nothing secret at rest.
Resource          common.resource
Suite Setup       Start Stack
Suite Teardown    Stop Stack

*** Test Cases ***
Register, Log In And Talk
    ${code}=    Register Patient
    ${out}=    Chat    ${code}    我今天覺得很累
    Should Contain    ${out}    今天想聊什麼
    Should Contain    ${out}    這樣對嗎
    Data Must Not Contain    ${PASS}
    Data Must Not Contain    ${CONTACT}
    Data Must Not Contain    很累

A Wrong Passphrase Is Refused
    ${code}=    Register Patient
    Chat    ${code}    passphrase=SYNTHETIC-not-the-right-one    rc=fail

A Weak Passphrase Never Leaves The Device
    ${r}=    Run Binary    uncle-client    ${RELAY}    ward-a    ${NODE KEY}    register    --stdin-secrets
    ...    stdin=同意\nshort\nshort\n678\nSYNTHETIC\n    rc=fail
    Should Contain    ${r.stderr}    at least 8

Registration Needs The Agreement
    ${r}=    Run Binary    uncle-client    ${RELAY}    ward-a    ${NODE KEY}    register    --stdin-secrets
    ...    stdin=不同意\n    rc=fail
    Should Contain    ${r.stderr}    not accepted

An Impostor Node Key Is Rejected Before Anything Is Sent
    ${other}=    Make Key    management    impostor
    ${r}=    Run Binary    uncle-client    ${RELAY}    ward-a    ${other}    register    --stdin-secrets
    ...    stdin=同意\n    rc=fail
    Should Contain    ${r.stderr}    nothing was sent

Deactivating Removes The Account
    ${code}=    Register Patient
    ${out}=    Chat    ${code}    /deactivate
    Should Contain    ${out}    完成
    File Should Not Exist    ${WORK}/data/patients/${code}.json
    Chat    ${code}    rc=fail
