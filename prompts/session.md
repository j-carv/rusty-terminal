Você está numa sessão autônoma do projeto de terminal. Faça UMA tarefa e encerre.

1. Leia CLAUDE.md, PROGRESS.md, BLOCKED.md e git log -20.
2. Se BLOCKED.md tiver 3 ou mais entradas do milestone atual, escreva "AGUARDANDO HUMANO" no topo do PROGRESS.md e encerre sem mudar código.
3. Pegue a próxima tarefa não marcada do milestone atual em PROGRESS.md. Se não houver tarefas, quebre o próximo milestone do PLAN.md em tarefas de no máximo ~1 hora, grave no PROGRESS.md e encerre.
4. Implemente com testes.
5. Rode scripts/verify.sh (Linux+Wine) ou .\verify.ps1 (Windows). Se falhar, corrija. Após 3 tentativas falhas: git restore ., registre em BLOCKED.md (tarefa, erro, hipótese) e encerre.
6. Verde: git commit com mensagem descritiva, marque a tarefa, escreva 2-3 linhas do que fez em PROGRESS.md, commit, encerre.
7. Se todos os critérios de aceite do milestone estiverem cumpridos, marque o milestone como concluído e avance o "milestone atual".
