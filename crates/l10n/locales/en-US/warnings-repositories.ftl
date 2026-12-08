# A location of a repository reached at several was skipped where it shouldn't have been.
# $position (text): the location's place in the list, from 1.
# $outcome (text): why, as a code: other-repository, secret-unavailable, template-invalid, repository-path-relative, secret-expansion-too-long, secret-in-process-arguments, location-too-many-credentials, silent, refused, not-a-repository or password-not-accepted.
warning-location-skipped = { $outcome ->
    [other-repository] Location { $position } holds another repository, so it was not used. Check its address.
    [secret-unavailable] Location { $position } was not tried, because a secret it needs could not be read.
    [template-invalid] Location { $position } was not tried, because one of its settings is not a valid template. The operation names the setting.
    [repository-path-relative] Location { $position } was not tried, because one of its paths is relative once resolved. Write an absolute path; the operation names the setting.
    [secret-expansion-too-long] Location { $position } was not tried, because one of its settings is too long once its references are resolved. The operation names the setting.
    [secret-in-process-arguments] Location { $position } was not tried, because a setting passed to a program holds a reference, which would show its secret. The operation names the setting.
    [location-too-many-credentials] Location { $position } was not tried, because its rclone connection string holds more credentials than a job can hide.
    [silent] Location { $position } did not answer, although its rule held.
    [refused] Location { $position } refused its credentials, although its rule held.
    [not-a-repository] Location { $position } holds no repository, although its rule held.
   *[other] Location { $position } did not accept the repository's password, although its rule held.
  }

# A location of a repository sends its credentials where whoever answers at its address can read them, so an impostor on the network could take them.
# $position (text): the location's place in the list, from 1.
# $cause (text): why: plain-http, unchecked-certificate, plain-endpoint, plain-rclone (an rclone connection string's url) or plain-ftp.
# $rule (text): network when the location has a rule about the network the machine is on, which a network made to look like the intended one passes too; none when it has no rule and is tried on every network.
# $locations (text): one for a repository of one location, which the page lists without locations, so the text speaks of the repository and not of $position; several otherwise.
# `http-cacert` is an option of the configuration, typed as it is: keep it a string literal.
# `ftps://` is the scheme an FTP endpoint is written with, typed as it is: keep it a string literal.
# `url` and `override.ca_cert` are settings of an rclone connection string, typed as they are: keep them string literals. rclone is a program's name: keep it as it is.
warning-location-plain-http-credentials = { $locations ->
    [one] { $rule ->
        [network] { $cause ->
            [unchecked-certificate] This repository accepts any certificate, and its rule can't tell the network it is meant for from one made to look like it, so on any network that passes the rule, whoever answers at its address can read its credentials. Check the certificate instead, with { "http-cacert" } for a private certificate authority's certificate: HTTPS that checks the certificate stops an impostor before the credentials are sent.
            [plain-endpoint] This repository sends its credentials to an address without HTTPS, and its rule can't tell the network it is meant for from one made to look like it, so on any network that passes the rule, whoever answers there can read them. Use HTTPS, which checks the server before the credentials are sent, with { "http-cacert" } for a private certificate authority's certificate.
            [plain-rclone] This repository sends its credentials through rclone to an address without HTTPS, and its rule can't tell the network it is meant for from one made to look like it, so on any network that passes the rule, whoever answers there can read them. Use HTTPS in the connection string's { "url" }, which checks the server before the credentials are sent, with { "override.ca_cert" } beside it for a private certificate authority's certificate.
            [plain-ftp] This repository sends its credentials over FTP without encryption, and its rule can't tell the network it is meant for from one made to look like it, so on any network that passes the rule, whoever answers at its address can read them. Write its endpoint with { "ftps://" } instead, which checks the server before the credentials are sent, or use a backend over HTTPS. { "http-cacert" } doesn't apply to FTP, so the operating system must trust the server's certificate, or the certificate authority that signed it.
           *[other] This repository sends its credentials over plain HTTP, and its rule can't tell the network it is meant for from one made to look like it, so on any network that passes the rule, whoever answers at its address can read them. Use HTTPS, which checks the server before the credentials are sent, with { "http-cacert" } for a private certificate authority's certificate.
        }
       *[none] { $cause ->
            [unchecked-certificate] This repository accepts any certificate, so on any network the machine is on, whoever answers at its address can read its credentials. Check the certificate instead, with { "http-cacert" } for a private certificate authority's certificate.
            [plain-endpoint] This repository sends its credentials to an address without HTTPS, so on any network the machine is on, whoever answers there can read them. Use HTTPS, with { "http-cacert" } for a private certificate authority's certificate.
            [plain-rclone] This repository sends its credentials through rclone to an address without HTTPS, so on any network the machine is on, whoever answers there can read them. Use HTTPS in the connection string's { "url" }, with { "override.ca_cert" } beside it for a private certificate authority's certificate.
            [plain-ftp] This repository sends its credentials over FTP without encryption, so on any network the machine is on, whoever answers at its address can read them. Write its endpoint with { "ftps://" } instead. { "http-cacert" } doesn't apply to FTP, so the operating system must trust the server's certificate, or the certificate authority that signed it.
           *[other] This repository sends its credentials over plain HTTP, so on any network the machine is on, whoever answers at its address can read them. Use HTTPS, with { "http-cacert" } for a private certificate authority's certificate.
        }
    }
   *[several] { $rule ->
        [network] { $cause ->
            [unchecked-certificate] Location { $position } accepts any certificate, and its rule can't tell the network it is meant for from one made to look like it, so on any network that passes the rule, whoever answers at its address can read its credentials. Check the certificate instead, with { "http-cacert" } for a private certificate authority's certificate: HTTPS that checks the certificate stops an impostor before the credentials are sent.
            [plain-endpoint] Location { $position } sends its credentials to an address without HTTPS, and its rule can't tell the network it is meant for from one made to look like it, so on any network that passes the rule, whoever answers there can read them. Use HTTPS, which checks the server before the credentials are sent, with { "http-cacert" } for a private certificate authority's certificate.
            [plain-rclone] Location { $position } sends its credentials through rclone to an address without HTTPS, and its rule can't tell the network it is meant for from one made to look like it, so on any network that passes the rule, whoever answers there can read them. Use HTTPS in the connection string's { "url" }, which checks the server before the credentials are sent, with { "override.ca_cert" } beside it for a private certificate authority's certificate.
            [plain-ftp] Location { $position } sends its credentials over FTP without encryption, and its rule can't tell the network it is meant for from one made to look like it, so on any network that passes the rule, whoever answers at its address can read them. Write its endpoint with { "ftps://" } instead, which checks the server before the credentials are sent, or use a backend over HTTPS. { "http-cacert" } doesn't apply to FTP, so the operating system must trust the server's certificate, or the certificate authority that signed it.
           *[other] Location { $position } sends its credentials over plain HTTP, and its rule can't tell the network it is meant for from one made to look like it, so on any network that passes the rule, whoever answers at its address can read them. Use HTTPS, which checks the server before the credentials are sent, with { "http-cacert" } for a private certificate authority's certificate.
        }
       *[none] { $cause ->
            [unchecked-certificate] Location { $position } accepts any certificate, so whoever answers at its address can read its credentials. Check the certificate instead, with { "http-cacert" } for a private certificate authority's certificate.
            [plain-endpoint] Location { $position } sends its credentials to an address without HTTPS, so whoever answers there can read them. Use HTTPS, with { "http-cacert" } for a private certificate authority's certificate.
            [plain-rclone] Location { $position } sends its credentials through rclone to an address without HTTPS, so whoever answers there can read them. Use HTTPS in the connection string's { "url" }, with { "override.ca_cert" } beside it for a private certificate authority's certificate.
            [plain-ftp] Location { $position } sends its credentials over FTP without encryption, so whoever answers at its address can read them. Write its endpoint with { "ftps://" } instead. { "http-cacert" } doesn't apply to FTP, so the operating system must trust the server's certificate, or the certificate authority that signed it.
           *[other] Location { $position } sends its credentials over plain HTTP, so whoever answers at its address can read them. Use HTTPS, with { "http-cacert" } for a private certificate authority's certificate.
        }
    }
  }

# Every location of a repository has a rule about the network the machine is on, so on a network where no rule holds, nothing can be tried.
# $locations (text): one for a repository of one location, which the page lists without locations, so the text speaks of the repository; several otherwise.
warning-location-every-ruled = { $locations ->
    [one] This repository has a rule, so a scheduled run is skipped on a network where it doesn't hold, and any other run fails there. Remove the rule to have the repository tried on every network.
   *[several] Every location of this repository has a rule, so a scheduled run is skipped on a network where none holds, and any other run fails there. Leave one location without a rule to have it tried on every network.
  }

# A repository's last location has a rule about the network the machine is on, and a scheduled plan backing up to it doesn't retry a failed run.
# $plan (text): the plan's ID, as the configuration file writes it. It is shown as it came.
# $locations (text): one for a repository of one location, which the page lists without locations, so the text speaks of the repository; several otherwise.
# `retry` is a key of the configuration file, typed as it is: keep it a string literal.
warning-location-last-ruled-no-retry = { $locations ->
    [one] The plan { $plan } doesn't retry a failed run, and this repository has a rule: when the repository can't be used, as while a network comes up after the machine wakes, its scheduled run fails until the next one. Set { "retry" } on the plan to try again sooner.
   *[several] The plan { $plan } doesn't retry a failed run, and this repository's last location has a rule: when no location can be used, as while a network comes up after the machine wakes, its scheduled run fails until the next one. Set { "retry" } on the plan to try again sooner.
  }

# A location's rule lists Wi-Fi networks by name, and this machine couldn't read the name of the network it is on, so that part of the rule doesn't hold and the location is skipped there.
# $position (text): the location's place in the list, from 1.
# $locations (text): one for a repository of one location, which the page lists without locations, so the text speaks of the repository and not of $position; several otherwise.
# `wired` and `wifi` are values of the configuration file, typed as they are: keep them string literals.
warning-location-rule-name-unreadable = { $locations ->
    [one] Ladderback can't read the name of the Wi-Fi network this machine is on, so the rule of this repository, which names Wi-Fi networks, doesn't apply here and the repository isn't used. A rule of { "wired" } or { "wifi" } alone needs no name.
   *[several] Ladderback can't read the name of the Wi-Fi network this machine is on, so the rule of location { $position }, which names Wi-Fi networks, doesn't apply here and the location is skipped. A rule of { "wired" } or { "wifi" } alone needs no name.
  }

# This machine's IPv4 traffic and its IPv6 traffic leave by different network links, and a location of the repository has a rule about the network: a rule holds only if it holds for both links.
# $ipv4 (text): the kind of link IPv4 traffic leaves by: wired, wifi, or other for a tunnel, a bridge or a phone's tethering.
# $ipv6 (text): the kind of link IPv6 traffic leaves by, as $ipv4.
# $locations (text): one for a repository of one location, which the page lists without locations, so the text speaks of the repository's rule; several otherwise.
# `ipv6.route-metric` is a setting of NetworkManager, typed as it is: keep it a string literal.
warning-location-rule-mixed-link = { $locations ->
    [one] This machine's traffic leaves by two links, IPv4 by { $ipv4 ->
        [wired] a wired network
        [wifi] Wi-Fi
       *[other] another link
    } and IPv6 by { $ipv6 ->
        [wired] a wired network
        [wifi] Wi-Fi
       *[other] another link
    }, so the rule of this repository holds here only if it holds for both. To have one link carry both, give it the lower route metric for IPv6 too, as { "ipv6.route-metric" } does in NetworkManager, or put it first in the service order of the Mac's network settings.
   *[several] This machine's traffic leaves by two links, IPv4 by { $ipv4 ->
        [wired] a wired network
        [wifi] Wi-Fi
       *[other] another link
    } and IPv6 by { $ipv6 ->
        [wired] a wired network
        [wifi] Wi-Fi
       *[other] another link
    }, so a location's rule holds here only if it holds for both. To have one link carry both, give it the lower route metric for IPv6 too, as { "ipv6.route-metric" } does in NetworkManager, or put it first in the service order of the Mac's network settings.
  }

