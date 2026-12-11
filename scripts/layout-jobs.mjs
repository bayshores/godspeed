/**
 * layout-jobs.mjs — the stand-in helper's fixed answer to each of godspeed's background jobs
 * (layout-helper.mjs): a graph run's facts, the topic grouping, the space check, a deadline's
 * request and a mock's questions and grades.
 * A job is told by the tool it must call, or by its request's first words.
 */

/** A passage's id in a tool's answer: a file id and a place in the file. */
export const PASSAGE = /f_[0-9a-f]{12}:\d+/;

export const sleep = (ms) => new Promise((done) => setTimeout(done, ms));

/** The day `days` from now on this computer's calendar, as YYYY-MM-DD. */
export const inDays = (days) => new Date(Date.now() + days * 86_400_000).toLocaleDateString("sv");

/** Every made-up name has letters that hang below the line (g, j, p, q, y), so the check for
 *  cut-off letters has something to catch. */
const DEADLINE = "Pop quiz: graphing";
/** Lab Algebra's facts by topic, so the Graph has topics that need and lead to others: Solving
 *  linear equations needs the first two and leads to the last two. */
const LAB_TOPICS = [
	{ name: "Inverse operations", material: "concept", facts: [["Undo in reverse", "To solve ax + b = c, subtract b from both sides, then divide by a."], ["Inverse operations", "Subtraction undoes addition and division undoes multiplication."]] },
	{ name: "Equality rules", material: "term", facts: [["Same change both sides", "Doing the same operation to both sides of an equation keeps it true."], ["No dividing by zero", "Dividing both sides of an equation by zero is never allowed."]] },
	{ name: "Solving linear equations", material: "procedure", facts: [["Isolate the variable", "Solving ax + b = c means isolating x by undoing each operation on it."], ["Check a solution", "Putting the answer back into the equation checks it."]] },
	{ name: "Graphing lines", material: "procedure", facts: [["Slope-intercept form", "y = mx + b has slope m and y-intercept b."], ["Crossing point", "Where two lines cross is the solution both equations share."]] },
	{ name: "Word problems", material: "procedure", facts: [["Translate words", "A word problem becomes an equation once each quantity has a symbol."], ["Units check", "An answer's units must match what the question asks for."]] },
];
const LAB_FACTS = LAB_TOPICS.flatMap((t) => t.facts);
const local = (name) => `p${LAB_FACTS.findIndex(([n]) => n === name) + 1}`;
/** Each chain joins two topics, which links them. */
const LAB_CHAINS = [
	[["Inverse operations"], "Isolate the variable"],
	[["Same change both sides"], "Isolate the variable"],
	[["Undo in reverse"], "Check a solution"],
	[["Isolate the variable"], "Crossing point"],
	[["Isolate the variable"], "Translate words"],
].map(([premises, conclusion]) => ({ premises: premises.map(local), conclusion: local(conclusion) }));
/** The second space's one file and its two facts. */
const BACKEND_FILE = "HTTP basics.md";
const BACKEND_FACTS = [
	["Status codes", "A 4xx status means the request was wrong; a 5xx status means the server failed."],
	["Idempotent methods", "Sending a PUT or DELETE twice leaves the server as sending it once does."],
];
/** A deadline whose mock is never answered: a screen shows it being written. */
export const SPRING_EXAM = "Spring exam: everything so far";

const MOCK_QUESTIONS = [
	{
		title: "Why undo in reverse",
		kind: "text",
		statement: "In your own words, explain why we undo the steps of $2x + 3 = 11$ in reverse order. Then solve it and check your answer.",
	},
	{
		title: "Solve ax + b = c",
		kind: "code",
		statement: "Write `solveLinear(a, b, c)` that returns the $x$ that solves $ax + b = c$. Here $a$ is never 0, and every number is a whole number.",
		function_name: "solveLinear",
		params: ["a", "b", "c"],
		examples: [{ args: "[2, 3, 11]", expected: "4" }, { args: "[5, -7, 18]", expected: "5" }, { args: "[1, 0, 0]", expected: "0" }],
	},
	{
		title: "Where two lines cross",
		kind: "text",
		statement: "The lines $y = 2x + 3$ and $y = -x + 9$ cross at one point.\n\nFind the point, and say how you could see from the graph alone that there is no second crossing.",
	},
];
const MOCK_GRADES = [
	{ question: "q1", verdict: "right", feedback: "You said that adding 3 came last, so it is undone first, and you checked $x = 4$ in the equation. That is the whole idea." },
	{ question: "q2", verdict: "partly", feedback: "The formula is right, but it returns a decimal when $c - b$ is not a multiple of $a$, for example `solveLinear(2, 1, 4)`. Say what your function should do then, or round on purpose." },
];

/** The deadline a mock's request is for, off the line that names it. */
const forWhat = (text) => /^They are preparing for: (.*)$/m.exec(text)?.[1] ?? "";

/** The check of Lab Algebra links the made-up file to the pop quiz; its request names the space's
 *  and the quiz's ids. The check of another space changes nothing. */
function checkAnswer(job, passage) {
	const space = /space_id (\S+?)\)/.exec(job.text)?.[1];
	const deadline = new RegExp(`- ${DEADLINE} \\([^)]*deadline_id (\\S+?),`).exec(job.text)?.[1];
	if (!space || !deadline || !passage) return { text: "Nothing to change." };
	return { text: "Linked the graphing notes to the quiz.", tool_calls: [{ name: "update_space_deadline", arguments: { space_id: space, deadline_id: deadline, file_ids: [passage.split(":")[0]] } }] };
}

/** The stand-in's answer to a job: `tools` are the names it may call, `text` its request,
 *  `passage` the made-up file's passage. `{ holds: true }` for a job that
 *  stays unanswered until it is stopped, null for a job it does not expect. */
export function jobAnswer(job, passage) {
	const has = (name) => job.tools.includes(name);
	if (has("write_mock_questions") && forWhat(job.text).includes(SPRING_EXAM)) return { holds: true };
	if (has("write_mock_questions")) return { tool_calls: [{ name: "write_mock_questions", arguments: { questions: MOCK_QUESTIONS } }] };
	if (has("grade_mock")) return { tool_calls: [{ name: "grade_mock", arguments: { grades: MOCK_GRADES } }] };
	if (has("submit_findings")) {
		// The second space's file, by its name or its heading.
		const backend = job.text.includes(BACKEND_FILE.replace(/\.md$/, ""));
		const propositions = (backend ? BACKEND_FACTS : LAB_FACTS).map(([name, statement], i) => ({ id: `p${i + 1}`, name, statement }));
		return { tool_calls: [{ name: "submit_findings", arguments: { propositions, chains: backend ? [] : LAB_CHAINS, reteaches: [] } }] };
	}
	// The grouping of Lab Algebra's facts: they come one per line as "id | name | statement".
	if (has("submit_topics")) {
		const ids = new Map([...job.text.matchAll(/(n_[0-9a-z]+) \| ([^|]+?) \|/g)].map((m) => [m[2], m[1]]));
		const topics = LAB_TOPICS.map((t) => ({ name: t.name, material: t.material, members: t.facts.map(([name]) => ids.get(name)).filter(Boolean) }));
		return { tool_calls: [{ name: "submit_topics", arguments: { topics } }] };
	}
	if (job.text.startsWith("Check space ")) return checkAnswer(job, passage);
	// A deadline's request: what it covers, a study guide or what it is like.
	if (/^(Work out what|Write a study guide|Rewrite what this deadline)/.test(job.text)) return { text: `${DEADLINE} covers solving linear equations by graphing and by moving terms across the equals sign.` };
	return null;
}
