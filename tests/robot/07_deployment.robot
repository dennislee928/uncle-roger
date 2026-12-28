*** Settings ***
Documentation     Container checks. Needs Docker; run with: run.sh --docker
Resource          common.resource
Test Tags         docker

*** Test Cases ***
Relay Memory Holds No Plaintext
    ${r}=    Run Process    ${ROOT}/gateway/scripts/memcheck.sh    timeout=20min    on_timeout=kill
    Log    ${r.stdout}
    Should Be Equal As Integers    ${r.rc}    0    ${r.stdout}\n${r.stderr}

Two Wards Answer Through A Segmented DMZ
    ${r}=    Run Process    ${ROOT}/gateway/scripts/dmz-test.sh    timeout=20min    on_timeout=kill
    Log    ${r.stdout}
    Should Be Equal As Integers    ${r.rc}    0    ${r.stdout}\n${r.stderr}
