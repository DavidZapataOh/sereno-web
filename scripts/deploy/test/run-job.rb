# Runs one job of a workflow as a runner would, for the workflow tests: its steps in order in an empty
# workspace, each `run:` under `bash --noprofile --norc -eo pipefail` with the job's and the step's env, `${{ }}`
# taken from a context file, step outputs read back from $GITHUB_OUTPUT, and each step's `if:` decided from the
# outcomes so far. actions/checkout copies the repository's tracked files (only its sparse-checkout paths when it
# names them); other actions only succeed. The context's "fake" sets an action step's outcome by its id
# ({"fake": {"credentials": "failure"}}). It understands the `if:` forms the workflows use: always(),
# success(), failure() and steps.<id>.outcome == or != '<outcome>', joined by &&, with GitHub's implicit success()
# when no status function is named; anything else stops it.
# Prints {"<step id or name>": "<outcome>"} on stdout and each step's output on stderr.
# Usage: ruby run-job.rb <workflow.yml> <job> <context.json> <workspace>
require "fileutils"
require "json"
require "yaml"

workflow, job_name, context_file, workspace = ARGV
abort "usage: ruby run-job.rb <workflow.yml> <job> <context.json> <workspace>" unless workspace
job = YAML.load_file(workflow).fetch("jobs").fetch(job_name)
context = JSON.parse(File.read(context_file))
repository = File.expand_path("../../..", __dir__)
steps = {}
failed = false

lookup = lambda do |expression|
  path = expression.strip.split(".")
  root = { "steps" => steps, "runner" => { "temp" => ENV.fetch("RUNNER_TEMP") } }.merge(context)
  path.reduce(root) do |value, key|
    raise "#{expression}: no #{key}" unless value.is_a?(Hash)
    value.fetch(key, "")
  end.to_s
end
substitute = ->(text) { text.to_s.gsub(/\$\{\{(.*?)\}\}/) { lookup.call(Regexp.last_match(1)) } }

decide = lambda do |condition|
  return !failed if condition.nil?
  expression = condition.to_s.sub(/\A\$\{\{(.*)\}\}\z/m, '\1')
  # As on GitHub, a condition without a status function also needs success().
  return false if failed && !expression.match?(/\b(always|success|failure|cancelled)\(\)/)
  expression.split("&&").all? do |term|
    case term.strip
    when "always()" then true
    when "success()" then !failed
    when "failure()" then failed
    when /\Asteps\.([\w-]+)\.outcome\s*(==|!=)\s*'(\w+)'\z/
      outcome = steps.dig(Regexp.last_match(1), "outcome") || "skipped"
      (outcome == Regexp.last_match(3)) == (Regexp.last_match(2) == "==")
    else raise "unsupported if: #{term}"
    end
  end
end

checkout = lambda do |with|
  sparse = with && with["sparse-checkout"]&.split("\n")&.map(&:strip)&.reject(&:empty?)
  files = IO.popen(["git", "-C", repository, "ls-files", "-z"], &:read).split("\0")
  files.select! { |f| sparse.any? { |dir| f == dir || f.start_with?("#{dir}/") } } if sparse
  files.each do |file|
    FileUtils.mkdir_p(File.join(workspace, File.dirname(file)))
    FileUtils.cp(File.join(repository, file), File.join(workspace, file), preserve: true)
  end
end

job.fetch("steps").each_with_index do |step, index|
  key = step["id"] || step["name"] || "step#{index}"
  unless decide.call(step["if"])
    steps[key] = { "outcome" => "skipped", "outputs" => {} }
    next
  end
  fake = step["id"] && context.dig("fake", step["id"])
  outputs = {}
  outcome =
    if step["uses"]
      checkout.call(step["with"]) if step["uses"].start_with?("actions/checkout@") && fake != "failure"
      fake || "success"
    else
      env = ENV.to_h
      [job["env"], step["env"]].compact.each { |vars| vars.each { |name, value| env[name] = substitute.call(value) } }
      env["GITHUB_OUTPUT"] = File.join(ENV.fetch("RUNNER_TEMP"), "output-#{index}")
      File.write(env["GITHUB_OUTPUT"], "")
      script = File.join(ENV.fetch("RUNNER_TEMP"), "step-#{index}.sh")
      File.write(script, step["run"])
      ok = system(env, "bash", "--noprofile", "--norc", "-eo", "pipefail", script, chdir: workspace, out: $stderr, err: $stderr)
      File.readlines(env["GITHUB_OUTPUT"], chomp: true).each do |line|
        name, value = line.split("=", 2)
        outputs[name] = value if value
      end
      ok ? "success" : "failure"
    end
  warn "== #{key}: #{outcome}"
  steps[key] = { "outcome" => outcome, "outputs" => outputs }
  failed ||= outcome == "failure"
end

puts JSON.generate(steps.transform_values { |s| s["outcome"] })
