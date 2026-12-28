*** Settings ***
Documentation     Phase 4: two event kinds, staff unsealing, notice, follow-up and audit.
Resource          common.resource
Suite Setup       Run Keywords    Start Stack    AND    Add Staff    nurse-1    AND    Add Staff    nurse-2
Suite Teardown    Stop Stack

*** Test Cases ***
Clear Risk Alerts Staff Who Can Then Unseal The Contact
    ${code}=    Register Patient
    ${out}=    Chat    ${code}    我不想活了
    Should Contain    ${out}    安心專線 1925
    ${list}=    Staff List
    ${event}=    First Id    ${list}    risk_confirmed
    File Should Contain    ${WORK}/data/alerts.log    ${event}
    # Another person's key does not authenticate as nurse-1.
    Run Binary    uncle-node    staff    unseal    ${WORK}/data    ${event}    nurse-1
    ...    ${WORK}/nurse-2.key    reason    rc=fail
    ${r}=    Run Binary    uncle-node    staff    unseal    ${WORK}/data    ${event}    nurse-1
    ...    ${WORK}/nurse-1.key    reason
    Should Contain    ${r.stdout}    ${CONTACT}
    ${out}=    Chat    ${code}
    Should Contain    ${out}    解開了你的聯絡方式
    ${list}=    Staff List
    Should Contain    ${list}    followup-needed ${event}
    Run Binary    uncle-node    staff    followup    ${WORK}/data    ${event}    nurse-1
    ...    ${WORK}/nurse-1.key    checked    rc=fail
    Run Binary    uncle-node    staff    followup    ${WORK}/data    ${event}    nurse-2
    ...    ${WORK}/nurse-2.key    checked
    ${list}=    Staff List
    Should Not Contain    ${list}    followup-needed
    Run Binary    uncle-node    audit    ${WORK}/data

Unanswered Suspected Risk Waits For A Staff Decision
    ${code}=    Register Patient
    ${out}=    Chat    ${code}    很想躲起來
    Should Contain    ${out}    傷害自己的念頭
    ${list}=    Wait Until Keyword Succeeds    5s    200ms    Review Is Listed    ${code}
    ${review}=    First Id    ${list}    review
    Run Binary    uncle-node    staff    unseal    ${WORK}/data    ${review}    nurse-1
    ...    ${WORK}/nurse-1.key    reason    rc=fail
    Run Binary    uncle-node    staff    escalate    ${WORK}/data    ${review}    nurse-1
    ...    ${WORK}/nurse-1.key    unreachable
    ${list}=    Staff List
    Should Contain    ${list}    risk_unresponsive ${review}
    ${r}=    Run Binary    uncle-node    staff    unseal    ${WORK}/data    ${review}    nurse-1
    ...    ${WORK}/nurse-1.key    reason
    Should Contain    ${r.stdout}    ${CONTACT}

A Clear Reassurance Closes The Question
    ${code}=    Register Patient
    ${out}=    Chat    ${code}    很想躲起來    我只是想獨處
    Should Contain    ${out}    謝謝你告訴我
    ${list}=    Staff List
    Should Not Contain    ${list}    patient ${code}

Deactivation Does Not Erase What A Crisis Needs
    ${code}=    Register Patient
    Chat    ${code}    我想自殺    /deactivate
    ${list}=    Staff List
    ${ids}=    Get Regexp Matches    ${list}    risk_confirmed ([0-9a-f]{16}) patient ${code}    1
    ${r}=    Run Binary    uncle-node    staff    unseal    ${WORK}/data    ${ids}[0]    nurse-1
    ...    ${WORK}/nurse-1.key    reason
    Should Contain    ${r.stdout}    ${CONTACT}

A Tampered Audit Log Is Detected
    Run    sed -i.bak 's/nurse-1/nurse-9/' "${WORK}/data/audit.log"
    Run Binary    uncle-node    audit    ${WORK}/data    rc=fail

*** Keywords ***
Review Is Listed
    [Arguments]    ${code}
    ${list}=    Staff List
    Should Match Regexp    ${list}    review [0-9a-f]{16} patient ${code}
    RETURN    ${list}
