@e2e
Feature: Sign in through a trusted reverse proxy
  A reverse proxy on the same machine can vouch for the admin on each
  request it sends over Ladderback's proxy socket, where the system says
  which account it runs as. An address proves nothing, loopback's included.
  Ladderback still owns the browser session and requires the admin password
  for step-up.

  Rule: Only the proxy's account on the proxy socket can vouch for the admin

    Scenario: A request over the proxy socket signs the admin in without asking for the password
      Given Ladderback is serving with a proxy socket and its admin password set
      When the proxy signs in "demo-admin" over the proxy socket
      Then the proxy sign-in starts a secure browser session
      Given a "GET" request for "/api/v1/status"
      And the request has the header "Remote-User: demo-admin"
      And the request has the session cookie
      When the request is sent over the proxy socket
      Then the request is answered with status 200

    Scenario: The TCP listener ignores Remote-User, even from loopback
      Given Ladderback is serving with a proxy socket and its admin password set
      When a client on loopback signs in "demo-admin" as the proxy would, over TCP
      Then the proxy sign-in starts no session
      Given a "GET" request for "/api/v1/status"
      And the request has the header "Remote-User: demo-admin"
      When the request is sent
      Then the request is refused with status 401 and the error code "sign-in-required"

    Scenario: Another account on the proxy socket gets no session
      Given Ladderback is serving with a proxy socket for another account and its admin password set
      When the proxy signs in "demo-admin" over the proxy socket
      Then the proxy sign-in starts no session
      And its log warns "Remote-User ignored on the proxy socket"

    Scenario: Only Ladderback's user can connect to the proxy socket
      Given Ladderback is serving with a proxy socket and its admin password set
      Then only Ladderback's user can connect to the proxy socket

    Scenario Outline: The proxy must send a single matching account
      Given Ladderback is serving with a proxy socket and its admin password set
      When the proxy signs in "<user>" over the proxy socket
      Then the proxy sign-in starts no session

      Examples:
        | user                  |
        | another-user          |
        | Demo-admin            |
        | demo-admin,demo-admin |

    Scenario: Repeated proxy identity headers are refused
      Given Ladderback is serving with a proxy socket and its admin password set
      And a "GET" request for "/api/v1/session"
      And the request has the header "X-Ladderback-Proxy-Sign-In: 1"
      And the request has the header "Remote-User: demo-admin"
      And the request has the header "Remote-User: demo-admin"
      When the request is sent over the proxy socket
      Then the proxy sign-in starts no session

    Scenario: Navigating to the session address does not sign in through the proxy
      Given Ladderback is serving with a proxy socket and its admin password set
      And a "GET" request for "/api/v1/session"
      And the request has the header "Remote-User: demo-admin"
      When the request is sent over the proxy socket
      Then the proxy sign-in starts no session

    Scenario: A background request cannot sign in through the proxy
      Given Ladderback is serving with a proxy socket and its admin password set
      And a "GET" request for "/api/v1/session"
      And the request has the header "Remote-User: demo-admin"
      And the request has the header "X-Ladderback-Proxy-Sign-In: 1"
      And the request has the header "X-Ladderback-Background: 1"
      When the request is sent over the proxy socket
      Then the proxy sign-in starts no session

  Rule: Proxy sign-in does not replace the admin password or the session checks

    Scenario: The proxy vouches for a browser session on each request
      Given Ladderback is serving with a proxy socket and its admin password set
      When the proxy signs in "demo-admin" over the proxy socket
      Then the proxy sign-in starts a secure browser session
      Given a "GET" request for "/api/v1/status"
      And the request has the session cookie
      When the request is sent over the proxy socket
      Then the request is refused with status 401 and the error code "sign-in-required"

    Scenario: A proxy session's cookie is no session over TCP
      Given Ladderback is serving with a proxy socket and its admin password set
      When the proxy signs in "demo-admin" over the proxy socket
      Then the proxy sign-in starts a secure browser session
      Given a "GET" request for "/api/v1/status"
      And the request has the header "Remote-User: demo-admin"
      And the request has the session cookie
      When the request is sent
      Then the request is refused with status 401 and the error code "sign-in-required"

    Scenario: A proxy session needs CSRF protection and the current password
      Given Ladderback is serving with a proxy socket and its admin password set
      When the proxy signs in "demo-admin" over the proxy socket
      Then the proxy sign-in starts a secure browser session
      Given a "POST" request for "/api/v1/admin-password"
      And the request has the header "Remote-User: demo-admin"
      And the request has the header "Content-Type: application/json"
      And the request has the session cookie
      When the request is sent over the proxy socket
      Then the request is refused with status 403 and the error code "csrf-token-invalid"
      Given the request has the session's CSRF token
      And the request has the body "{\"new-password\":\"another-admin-pass\"}"
      When the request is sent over the proxy socket
      Then the request is refused with status 403 and the error code "current-password-wrong"

    Scenario: Creating an API token requires password sign-in
      Given Ladderback is serving with a proxy socket and its admin password set
      When the proxy signs in "demo-admin" over the proxy socket
      Then the proxy sign-in starts a secure browser session
      Given a "POST" request for "/api/v1/tokens"
      And the request has the header "Remote-User: demo-admin"
      And the request has the header "Content-Type: application/json"
      And the request has the session cookie
      And the request has the session's CSRF token
      And the request has the body "{\"label\":\"demo-token\",\"permissions\":{\"backups\":\"read\"}}"
      When the request is sent over the proxy socket
      Then the request is refused with status 403 and the error code "password-sign-in-required"
      Given a "GET" request for "/api/v1/tokens"
      And the request has the header "Remote-User: demo-admin"
      And the request has the session cookie
      When the request is sent over the proxy socket
      Then the API token list is empty

    Scenario: The proxy session ends at local sign-out even after the proxy stops vouching
      Given Ladderback is serving with a proxy socket and its admin password set
      When the proxy signs in "demo-admin" over the proxy socket
      Then the proxy sign-in starts a secure browser session
      Given a "DELETE" request for "/api/v1/session"
      And the request has the header "Content-Type: application/json"
      And the request has the session cookie
      And the request has the session's CSRF token
      When the request is sent over the proxy socket
      Then the request is answered with status 200
      Given a "GET" request for "/api/v1/status"
      And the request has the header "Remote-User: demo-admin"
      And the request has the session cookie
      When the request is sent over the proxy socket
      Then the request is refused with status 401 and the error code "sign-in-required"

    Scenario: The proxy session is not restored after a daemon restart
      Given Ladderback is serving with a proxy socket and its admin password set
      When the proxy signs in "demo-admin" over the proxy socket
      Then the proxy sign-in starts a secure browser session
      When Ladderback is restarted
      Given a "GET" request for "/api/v1/status"
      And the request has the header "Remote-User: demo-admin"
      And the request has the session cookie
      When the request is sent over the proxy socket
      Then the request is refused with status 401 and the error code "sign-in-required"

    Scenario: A proxy socket left by a daemon that was killed doesn't stop the next start
      Given Ladderback is serving with a proxy socket and its admin password set
      When Ladderback is stopped
      And Ladderback is restarted
      And the proxy signs in "demo-admin" over the proxy socket
      Then the proxy sign-in starts a secure browser session

    Scenario: A bearer credential is checked instead of signing in through the proxy
      Given Ladderback is serving with a proxy socket and its admin password set
      And a "GET" request for "/api/v1/session"
      And the request has the header "X-Ladderback-Proxy-Sign-In: 1"
      And the request has the header "Remote-User: demo-admin"
      And the request has the header "Authorization: Bearer invalid"
      When the request is sent over the proxy socket
      Then the request is refused with status 401 and the error code "api-token-invalid"

    Scenario: The admin password still signs in without the proxy
      Given Ladderback is serving with a proxy socket and its admin password set
      When the admin signs in over HTTP with "demo-admin-pass"
      Given a "GET" request for "/api/v1/status"
      And the request has the session cookie
      When the request is sent
      Then the request is answered with status 200
      Given the request has the header "Remote-User: demo-admin"
      When the request is sent
      Then the request is answered with status 200

  Rule: A proxy configuration Ladderback can't hold to stops the start

    Scenario: Configuring a trusted proxy without an admin password refuses startup
      Given Ladderback is configured with a trusted proxy for the account "demo-admin"
      When Ladderback starts with its trusted proxy configuration
      Then Ladderback refuses to start, naming "ladderback set-password"

    Scenario Outline: A trusted proxy given by address refuses startup, naming the socket mode
      Given Ladderback is configured with the trusted proxy "<address>"
      When Ladderback starts with its trusted proxy configuration
      Then Ladderback refuses to start, naming "unix:"

      Examples:
        | address    |
        | 127.0.0.1  |
        | ::1        |
        | 192.0.2.10 |

    Scenario: A trusted proxy list must name the proxy's account
      Given Ladderback is configured with no trusted proxy
      When Ladderback starts with its trusted proxy configuration
      Then Ladderback refuses to start, naming "trusted-proxies"

    Scenario: A proxy account the system doesn't have refuses startup
      Given the admin password "demo-admin-pass" is set
      And Ladderback is configured with the trusted proxy "unix:ladderback-no-such-account"
      When Ladderback starts with its trusted proxy configuration
      Then Ladderback refuses to start, naming "ladderback-no-such-account"

    Scenario: A trusted proxy's admin account must be one exact name
      Given the admin password "demo-admin-pass" is set
      And Ladderback is configured with a trusted proxy for the account "two words"
      When Ladderback starts with its trusted proxy configuration
      Then Ladderback refuses to start, naming "admin-user"

    Scenario: A proxy socket another program serves stops the start
      Given the admin password "demo-admin-pass" is set
      And Ladderback is configured with a trusted proxy for the account "demo-admin"
      And another program serves at the proxy socket's path
      When Ladderback starts with its trusted proxy configuration
      Then Ladderback refuses to start, naming "in use"
