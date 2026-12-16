//! [`Planning`]'s work on each job of the workflow: a planned job's plan, hash check and pass
//! marker, and a guard on an unplanned job that needs a planned one.

use super::*;

impl<'a> Planning<'a> {
    /// Makes a rendered job a planned one: it waits for the planner, runs unless the plan is
    /// `skip`, and outputs the hash it computed for the gate to record, whether it passed, and
    /// whether it ran without a plan.
    pub(crate) fn plan(&self, job: &'a JobDefinition, job_map: &mut Mapping) -> Result<()> {
        let plan = format!(
            "needs.{PLAN_JOB}.outputs.{} != 'skip'",
            self.output("plan", &job.id)
        );
        self.set_condition(job, job_map, Some(plan))?;
        need_planner(job_map);

        let outputs = job_map
            .entry("outputs".into())
            .or_insert_with(|| Value::Mapping(Mapping::new()));
        let Value::Mapping(outputs) = outputs else {
            bail!("job '{}': `outputs` must be a mapping", job.id);
        };
        for output in [HASH_OUTPUT, PASSED, UNCHECKED, UNPLANNED] {
            if outputs.contains_key(output) {
                bail!(
                    "job '{}' has an output named `{output}`, which cigen sets in a workflow with `skip: planner`: rename it",
                    job.id
                );
            }
        }
        // A GitHub matrix records one pass for all its entries, under its unit hash.
        let matrix = cigen::planning::runs_github_matrix(job);
        if matrix {
            outputs.insert(
                UNCHECKED.into(),
                Value::String(format!("${{{{ steps.{PASSED}.outputs.{UNCHECKED} }}}}")),
            );
        }
        let hash = if matrix {
            crate::hash_step::UNIT_OUTPUT
        } else {
            "job_hash"
        };
        outputs.insert(
            HASH_OUTPUT.into(),
            Value::String(format!("${{{{ steps.compute_hash.outputs.{hash} }}}}")),
        );
        outputs.insert(
            PASSED.into(),
            Value::String(format!("${{{{ steps.{PASSED}.outputs.{PASSED} }}}}")),
        );
        // The planner writes `run` or `skip` for every planned job, so a job that runs with
        // neither had no plan.
        outputs.insert(
            UNPLANNED.into(),
            Value::String(format!(
                "${{{{ needs.{PLAN_JOB}.outputs.{} == '' && 'true' || '' }}}}",
                self.output("plan", &job.id)
            )),
        );
        Ok(())
    }

    /// Gives a job the planner doesn't plan, but which waits for a planned job, the condition a
    /// planned job gets (without the plan): GitHub's implicit `success()` covers every job a job
    /// depends on, directly or not, so `cigen_plan` failing (or a planned job's plan being
    /// `skip`) would otherwise skip it. A job whose own `if` decides for itself keeps it.
    pub(crate) fn guard(&self, job: &'a JobDefinition, job_map: &mut Mapping) -> Result<()> {
        // A job whose own `if` decides for itself keeps it as written: one left out for that,
        // or a downloader that would be planned for it but always runs (`planned_despite_status`).
        let decides_itself = condition::configured_condition(job)?
            .is_some_and(|own| condition::decides_itself(&own));
        let follows =
            self.follows_a_planned_job(job) || crate::left_out::follows_one(self.jobs, job);
        if self.is_planned(&job.id) || decides_itself || !follows {
            return Ok(());
        }
        self.set_condition(job, job_map, None)
    }

    /// Replaces the job's `if` with `!cancelled()`, then `plan`, then a clause for each job it
    /// needs (and, when a need's `if` decides for itself, one that no job behind it failed:
    /// `behind.rs`), then its own `if`. A `success()` in its own `if` becomes those
    /// clauses instead: GitHub's `success()` is false when a need was skipped, including one the
    /// plan skipped.
    fn set_condition(
        &self,
        job: &'a JobDefinition,
        job_map: &mut Mapping,
        plan: Option<String>,
    ) -> Result<()> {
        let own = condition::own_condition(&job.id, job_map.remove("if").as_ref())?;
        if let Some(own) = own.as_deref().filter(|own| condition::decides_itself(own)) {
            // A planned downloader whose `if` decides for itself (`planned_despite_status`): its
            // own `if` says how its needs' results count, and the plan whether it runs. Other
            // jobs that decide for themselves never get here (`guard`).
            let Some(plan) = plan else {
                bail!(
                    "job '{}': cigen would rewrite an `if` that decides for itself",
                    job.id
                );
            };
            let clauses = [format!("({own})"), plan];
            job_map.insert(
                "if".into(),
                Value::String(format!("${{{{ {} }}}}", clauses.join(" && "))),
            );
            return Ok(());
        }
        let mut clauses = vec!["!cancelled()".to_string()];
        clauses.extend(plan);
        // `!cancelled()` turns off GitHub's rule that a job whose need failed is skipped (so a
        // failed planner runs everything): these put it back for the job's own needs.
        let mut passed = Vec::new();
        let mut reads_plan = false;
        for need in self.needs(job) {
            // A need its triggers leave out of this run (#833, `left_out.rs`) holds nothing back.
            let left_out = crate::left_out::alternative(self.jobs, need)
                .map(|left_out| format!(" || {left_out}"))
                .unwrap_or_default();
            passed.push(if self.is_planned(need) {
                reads_plan = true;
                format!(
                    "(needs.{need}.result == 'success' || needs.{PLAN_JOB}.outputs.{} == 'skip'{left_out})",
                    self.output("plan", need)
                )
            } else if left_out.is_empty() {
                format!("needs.{need}.result == 'success'")
            } else {
                format!("(needs.{need}.result == 'success'{left_out})")
            });
        }
        // Behind a need whose `if` decides for itself, a check that no job behind it failed
        // (`behind.rs`).
        let deciding = self.deciding_needs(job);
        passed.extend(deciding.iter().map(|need| behind::clause(need)));
        self.checked
            .borrow_mut()
            .extend(deciding.iter().map(|need| need.to_string()));
        let passed = if passed.is_empty() {
            "true".to_string()
        } else {
            passed.join(" && ")
        };
        match own {
            Some(own) => match condition::replace_success(&own, &passed) {
                Some(own) => clauses.push(format!("({own})")),
                None => {
                    clauses.push(passed);
                    clauses.push(format!("({own})"));
                }
            },
            None => clauses.push(passed),
        }
        clauses.retain(|clause| clause != "true");
        job_map.insert(
            "if".into(),
            Value::String(format!("${{{{ {} }}}}", clauses.join(" && "))),
        );
        // GitHub's `needs` context holds only a job's own needs: a clause reading a planned
        // need's plan needs the planner itself, or it reads nothing and the job never runs when
        // that need's plan is `skip` (a job left out that runs `after` a planned one).
        if reads_plan {
            need_planner(job_map);
        }
        for need in deciding {
            add_need(job_map, &behind::check_job(need));
        }
        Ok(())
    }
}
