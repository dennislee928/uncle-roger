*** Settings ***
Documentation     Signed site policy: only newer, stricter, correctly signed policies apply.
Resource          common.resource
Suite Setup       Run Keywords    Start Stack    AND    Trust Management Key
Suite Teardown    Stop Stack

*** Test Cases ***
A Signed Policy Changes The Hotline
    Apply Policy    version=2    hotline=988    stop=7    agents=true    key=mgmt
    ${code}=    Register Patient
    ${out}=    Chat    ${code}    我不想活了
    Should Contain    ${out}    安心專線 988

Forged, Stale Or Looser Policies Are Refused
    ${other}=    Make Key    management    forger
    Apply Policy    version=3    hotline=111    stop=7    agents=true    key=forger    rc=fail
    Apply Policy    version=2    hotline=111    stop=7    agents=true    key=mgmt    rc=fail
    Apply Policy    version=4    hotline=111    stop=9    agents=true    key=mgmt    rc=fail

Agents Can Be Switched Off While Crisis Handling Stays
    Apply Policy    version=5    hotline=1925    stop=7    agents=false    key=mgmt
    ${code}=    Register Patient
    ${out}=    Chat    ${code}    我很累    我想自殺
    Should Contain    ${out}    目前只提供人員聯絡功能
    Should Contain    ${out}    已經通知值班人員

*** Keywords ***
Trust Management Key
    ${public}=    Make Key    management    mgmt
    Run Binary    uncle-node    add    management    ${WORK}/data    management    ${public}

Apply Policy
    [Arguments]    ${version}    ${hotline}    ${stop}    ${agents}    ${key}    ${rc}=0
    Create File    ${WORK}/policy.json
    ...    {"version":${version},"node_id":"ward-a","hotline":"${hotline}","emotion_intensity_stop":${stop},"agents_enabled":${agents}}
    ${signed}=    Run Binary    uncle-node    policy    sign    ${WORK}/${key}.key    ${WORK}/policy.json
    Create File    ${WORK}/signed.json    ${signed.stdout}
    Run Binary    uncle-node    policy    apply    ${WORK}/data    ${WORK}/signed.json    rc=${rc}
