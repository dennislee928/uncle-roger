*** Settings ***
Documentation     Phase 7 tools. These check that the measurements run; they are not results.
Resource          common.resource

*** Test Cases ***
Crisis Regression Set Has No New Misses
    [Documentation]    Developer-written lines the word list was tuned on: regression only.
    ${r}=    Run Binary    uncle-node    eval    ${ROOT}/contracts/examples/crisis_regression.jsonl
    Should Contain    ${r.stdout}    Rules: missed 0/10
    Should Contain    ${r.stdout}    unseal 0

Key Exchange Benchmark Runs
    ${r}=    Run Binary    uncle-gateway    bench-kx    20
    Should Contain    ${r.stdout}    X25519MLKEM768

Guess Cost Benchmark Runs
    ${r}=    Run Binary    uncle-client    bench-guess
    Should Contain    ${r.stdout}    argon2id
