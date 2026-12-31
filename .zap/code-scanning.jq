# Turns ZAP's SARIF report into one that GitHub's code scanning accepts.
#
# ZAP gives each alert the URL it was found at as its location, but code
# scanning only takes files in the repository. So each finding (a rule and its
# message) becomes one alert on the scan plan, $plan, listing the paths it was
# found at. The fingerprint is the rule and message, so the alert stays the
# same from run to run however the plan changes. Informational results (level
# "none") are left out; they are in the HTML report with every request and
# response.
#
# Use: jq --arg plan .zap/scan.yaml -f .zap/code-scanning.jq zap.sarif.json

def path_of: sub("^[a-z]+://[^/]+"; "") | if . == "" then "/" else . end;

.runs |= map(
  .results |= (
    map(select(.level != "none"))
    | group_by([.ruleId, .message.text])
    | map(
        ([.[].locations[]?.physicalLocation.artifactLocation.uri | path_of] | unique) as $paths
        | {
            ruleId: .[0].ruleId,
            level: .[0].level,
            message: {
              text: (
                .[0].message.text
                + "\n\nFound at \($paths | length) path(s): "
                + ($paths[0:25] | join(", "))
                + (if ($paths | length) > 25 then " and \(($paths | length) - 25) more" else "" end)
                + ". The zap-report artifact of the run has each request and response."
              )
            },
            locations: [{
              physicalLocation: {
                artifactLocation: {uri: $plan},
                region: {startLine: 1}
              }
            }],
            partialFingerprints: {primaryLocationLineHash: "\(.[0].ruleId)/\(.[0].message.text)"}
          }
      )
  )
)
