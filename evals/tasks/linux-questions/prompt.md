# Answer a question about the Linux kernel

The Linux kernel source is in `{tree}`.

Question: {question}

Answer it from the source, and give the location in the source that shows
your answer. Write both to `{answer_file}`, as exactly these two lines:

```
answer: <the answer>
location: <path>:<line>
```

The answer is a single word or value: `yes` or `no`, or the name, number,
error code or path the question asks for, with no units and no explanation.
The path is relative to `{tree}` (for example `fs/open.c`), and the line is
any line of the definition that shows the answer, such as the one that starts
it.

Don't use the network. Stop once the file is written.
